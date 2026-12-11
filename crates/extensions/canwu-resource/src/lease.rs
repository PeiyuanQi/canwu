use crate::{
    ResourceAccountId, ResourceAllocationLegId, ResourceDemandId, ResourceError,
    ResourceOperationKey, ResourceRevision, ResourceTransferId, canonical_digest,
};
use canwu_api::{DomainRecordVersionRef, KnowledgeHolderRef, SimTime};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Formatter};

pub const MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE: u16 = 16;
/// The most terminal records a batch completion lease reserves
/// ([`EligibilityEnvelopeV1::operation_batch`]). A batch lease reserves
/// at most what its members and a closing `Release` write
/// ([`batch_lease_can_fit`]), within this cap, and once members settle
/// only what its unsettled members and its `Release` may still write; a
/// lease of one operation reserves [`MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE`]
/// until it ends. A larger reservation also costs more completion units,
/// 1,024 a record ([`CompletionCapacityRecipeV1::batch_lease_units`]), and
/// needs a root whose `max_archive_candidates` is at least the reservation
/// plus 2.
pub const MAX_BATCH_COMPLETION_RECEIPTS: u16 = 64;
pub const MAX_COMPLETION_MUTATIONS_PER_LIFECYCLE: u16 = 32;
pub const MAX_COMPLETION_REPORTS_PER_HOLDER: u16 = 8;
pub const MAX_COMPLETION_BYTES_PER_LIFECYCLE: u32 = 256 * 1024;
pub const MAX_GRANTS_PER_ACQUISITION: usize = 8;
pub const MAX_PENDING_LEASE_ACQUISITIONS_PER_AUTHORITY: usize = 16;
/// The participant bound. The live external completion participants of a
/// root ([`ExternalCompletionParticipantBookV1::grants`]) stay within it, and
/// so do live participants, completed ones awaiting their reports, and the
/// records of ended participants waiting in the archive queue together. A
/// new participant waits (back-pressure) rather than break it, or the
/// outcome bound [`MAX_WAITING_RESOURCE_OUTCOMES`].
pub const MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL: usize = 1_024;
/// The outcomes one external completion participant can add to the archive
/// queue over its life: one each for its prepare, its consume, its
/// completion, and its release, whose operation keys its acquisition alone
/// derives, and one for the expiry that ends it. Its grant's outcome is
/// measured for room like ordinary work and never queues, and so is a late
/// step once its record is a hot archive candidate.
pub const MAX_QUEUED_OUTCOMES_PER_EXTERNAL_PARTICIPANT: usize = 5;
/// The outcome bound: the outcomes waiting in the archive queue stay within
/// it. Every waiting outcome belongs to a granted participant, and a new
/// participant waits unless the waiting outcomes and
/// [`MAX_QUEUED_OUTCOMES_PER_EXTERNAL_PARTICIPANT`] for each participant
/// whose steps still queue (live, completed and awaiting its reports, or
/// waiting in the archive queue), itself included, stay within it.
pub const MAX_WAITING_RESOURCE_OUTCOMES: usize =
    MAX_QUEUED_OUTCOMES_PER_EXTERNAL_PARTICIPANT * MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL;
pub const MAX_RESERVED_PENDING_SLOTS_PER_AUTHORITY: u16 = 16;
pub const MAX_REQUEST_TOKENS_PER_AUTHORITY: u16 = 16;
pub const REQUEST_TOKEN_REFILL_INTERVAL_MINUTES: u64 = 1;
pub const MIN_REACQUIRE_COOLDOWN_MINUTES: u64 = 1;
pub const MAX_ROOT_ACQUISITIONS_PER_AUTHORITY_PER_SIM_TIME: u16 = 16;
pub const PREACTIVATION_LEASE_TTL_BOUNDARIES: u64 = 8;
pub const ACTIVATION_GUARD_BOUNDARIES: u64 = 2;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct CompletionLeaseAcquisitionId(String);

impl CompletionLeaseAcquisitionId {
    pub fn new(value: impl Into<String>) -> Result<Self, ResourceError> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.len() <= 160
            && value.contains(':')
            && value.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':' | b'/')
            });
        if !valid {
            return Err(ResourceError::InvalidIdentifier(
                "completion lease acquisition must be a namespaced identifier".to_owned(),
            ));
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for CompletionLeaseAcquisitionId {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CompletionLeaseAcquisitionId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct CompletionCapacityGrantId(String);

impl CompletionCapacityGrantId {
    pub fn new(value: impl Into<String>) -> Result<Self, ResourceError> {
        let value = value.into();
        if value.is_empty() || value.len() > 160 || !value.contains(':') {
            return Err(ResourceError::InvalidIdentifier(
                "completion capacity grant must be a namespaced identifier".to_owned(),
            ));
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for CompletionCapacityGrantId {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CompletionCapacityGrantId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionPolicyClassV1 {
    Guaranteed,
    SharedBurst,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionCapacityRecipeV1 {
    pub receipts: u16,
    pub mutations: u16,
    pub reports_per_holder: u16,
    pub holders: u16,
    pub bytes: u32,
}

impl CompletionCapacityRecipeV1 {
    /// Refuses a recipe over a lifecycle maximum, with at most
    /// [`MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE`] receipts.
    ///
    /// # Errors
    ///
    /// [`ResourceError::LimitExceeded`] for a recipe over a maximum.
    pub fn validate(&self) -> Result<(), ResourceError> {
        self.validate_up_to(MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE)
    }

    /// [`Self::validate`] for the lease whose envelope is `envelope`: a batch
    /// lease may reserve up to [`MAX_BATCH_COMPLETION_RECEIPTS`] receipts.
    pub(crate) fn validate_for(
        &self,
        envelope: &EligibilityEnvelopeV1,
    ) -> Result<(), ResourceError> {
        if envelope.operation_batch.is_empty() {
            self.validate()
        } else {
            self.validate_up_to(MAX_BATCH_COMPLETION_RECEIPTS)
        }
    }

    fn validate_up_to(&self, max_receipts: u16) -> Result<(), ResourceError> {
        if self.receipts == 0
            || self.receipts > max_receipts
            || self.mutations == 0
            || self.mutations > MAX_COMPLETION_MUTATIONS_PER_LIFECYCLE
            || self.reports_per_holder > MAX_COMPLETION_REPORTS_PER_HOLDER
            || self.bytes == 0
            || self.bytes > MAX_COMPLETION_BYTES_PER_LIFECYCLE
        {
            return Err(ResourceError::LimitExceeded(
                "completion recipe exceeds one or more lifecycle maxima".to_owned(),
            ));
        }
        Ok(())
    }

    /// Fixed canonical lease cost used by independent consumers.
    pub fn canonical_units(&self) -> Result<u64, ResourceError> {
        self.validate()?;
        self.units()
    }

    /// The completion units a batch lease with this recipe costs, as its
    /// activation charges them against its partition and the run budget:
    /// [`Self::canonical_units`], with up to [`MAX_BATCH_COMPLETION_RECEIPTS`]
    /// receipts.
    ///
    /// # Errors
    ///
    /// [`ResourceError::LimitExceeded`] for a recipe over a lifecycle maximum.
    pub fn batch_lease_units(&self) -> Result<u64, ResourceError> {
        self.validate_up_to(MAX_BATCH_COMPLETION_RECEIPTS)?;
        self.units()
    }

    /// [`Self::canonical_units`] of the recipe of the lease whose envelope is
    /// `envelope`, checked as [`Self::validate_for`] checks it.
    pub(crate) fn units_for(&self, envelope: &EligibilityEnvelopeV1) -> Result<u64, ResourceError> {
        self.validate_for(envelope)?;
        self.units()
    }

    fn units(&self) -> Result<u64, ResourceError> {
        let report_count = u64::from(self.reports_per_holder)
            .checked_mul(u64::from(self.holders))
            .ok_or(ResourceError::Overflow)?;
        u64::from(self.receipts)
            .checked_mul(1_024)
            .and_then(|value| value.checked_add(u64::from(self.mutations) * 256))
            .and_then(|value| value.checked_add(report_count * 512))
            .and_then(|value| value.checked_add(u64::from(self.bytes).div_ceil(1_024)))
            .ok_or(ResourceError::Overflow)
    }

    pub fn digest(&self) -> Result<String, ResourceError> {
        canonical_digest("canwu.resource.completion-recipe.v1", self)
    }
}

/// The one irreversible resource operation a completion lease authorizes:
/// its kind and the quantity it moves.
///
/// A lease's targets say *what* its operation may touch, not *which*
/// operation it is: an outflow, an inflow credit, and an account loss with a
/// record cause all lock an account and an external record. The application
/// that issues a lease for a holder binds it to the operation it means, and
/// the lease then authorizes that operation alone: redeeming it for another
/// kind or another quantity is refused, a tracked command at admission
/// (it takes no operation key) and any redemption at settlement as its
/// recorded rejection.
///
/// The quantity is the one the operation moves: the credit, outflow, or loss
/// quantity; the allocation leg's quantity for a consumption or a transfer
/// start (each leg's own for an exchange leg); the sum of the items' legs for
/// a consumption batch; and the escrow a terminal transfer disposition
/// settles.
///
/// A binding of a `CompleteTransfer` lease may also name the disposition
/// (`disposition`), so a lease issued for a loss is not redeemed for an
/// acceptance; without it, any disposition of that escrow is admitted.
///
/// A tracked external inflow `Credit` requires a lease bound to exactly that
/// credit. Every other redemption checks a binding when its lease has one.
/// Only the issuer of a lease writes its binding: a holder's tracked
/// `Acquire` that carries one is refused.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionOperationBindingV1 {
    pub kind: crate::ResourceOperationKind,
    pub quantity: u64,
    /// The terminal disposition a `CompleteTransfer` lease authorizes, when
    /// its issuer names one. Omitted from the canonical encoding while
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<crate::ResourceTransferDispositionKindV1>,
}

impl CompletionOperationBindingV1 {
    /// A binding to an operation of `kind` that moves `quantity`, of any
    /// disposition.
    #[must_use]
    pub const fn new(kind: crate::ResourceOperationKind, quantity: u64) -> Self {
        Self {
            kind,
            quantity,
            disposition: None,
        }
    }

    /// This binding, naming the terminal disposition it authorizes.
    #[must_use]
    pub const fn with_disposition(
        mut self,
        disposition: crate::ResourceTransferDispositionKindV1,
    ) -> Self {
        self.disposition = Some(disposition);
        self
    }

    /// Whether the binding admits a redemption by an operation of `kind`,
    /// of the transfer disposition `disposition` (`None` for any other
    /// operation), that moves `quantity`. A `None` quantity is one the
    /// redemption does not know yet, which only the settlement checks.
    #[must_use]
    pub fn admits(
        &self,
        kind: crate::ResourceOperationKind,
        disposition: Option<crate::ResourceTransferDispositionKindV1>,
        quantity: Option<u64>,
    ) -> bool {
        self.kind == kind
            && self
                .disposition
                .is_none_or(|bound| Some(bound) == disposition)
            && quantity.is_none_or(|quantity| quantity == self.quantity)
    }
}

/// The most operations one batch completion lease binds
/// ([`EligibilityEnvelopeV1::operation_batch`]). The terminal records its
/// members write bound a batch further ([`batch_lease_can_fit`]).
pub const MAX_COMPLETION_BATCH_MEMBERS: usize = 6;

/// The terminal records a batch completion lease reserves besides its
/// members': the outcome and receipt of a closing `Release`, which is
/// reserved work. Its single-step activation's outcome and receipt are not
/// reserved: the activation is ordinary work, measured when the lease is
/// taken beside every reservation, the new lease's own included.
pub const COMPLETION_BATCH_LEASE_RECORDS: usize = 2;

/// The terminal records a batch member of `kind` writes when it settles,
/// apart from those its declared counts add ([`CompletionBatchMemberV1::terminal_records`]);
/// its lease reserves them for it. Each member writes its outcome and
/// completion receipt, plus
///
/// - for a `Loss`, the loss record (3);
/// - for a `BeginTransfer`, the advances its transfer makes while the lease
///   holds it, which are reserved work: its dispatch, its arrival, and one
///   recall (a cancellation, or a return from `ArrivalPending`, which a
///   transfer makes at most once) (5). The receipt of a start is written
///   when the transfer ends. Each intermediate link adds 1
///   ([`CompletionBatchMemberV1::intermediate_links`]);
/// - for a `CompleteTransfer`, of any disposition, the transfer's terminal
///   record, a fulfillment, a loss, or an outflow record, and its demand's
///   closure record (5). The closure also writes the allocation leg and the
///   reservation of each of the demand's reservations: 2 each
///   ([`CompletionBatchMemberV1::closure_reservations`]).
///
/// A `Credit` or an `ExternalOutflow` writes 2. `None` for a kind a batch
/// does not bind.
#[must_use]
pub const fn completion_batch_member_records(kind: crate::ResourceOperationKind) -> Option<usize> {
    match kind {
        crate::ResourceOperationKind::Credit | crate::ResourceOperationKind::ExternalOutflow => {
            Some(2)
        }
        crate::ResourceOperationKind::Loss => Some(3),
        crate::ResourceOperationKind::BeginTransfer
        | crate::ResourceOperationKind::CompleteTransfer => Some(5),
        _ => None,
    }
}

/// The most intermediate links a `BeginTransfer` member declares
/// ([`CompletionBatchMemberV1::intermediate_links`]): a transfer records at
/// most its dispatch and thirteen intermediate links in transit
/// ([`crate::MAX_RESOURCE_TRANSFER_LINKS`]).
pub const MAX_BATCH_MEMBER_INTERMEDIATE_LINKS: u16 = 13;

/// Why a batch completion lease cannot be taken ([`batch_lease_can_fit`]).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionBatchBudgetReasonV1 {
    /// The batch binds no operation.
    Empty,
    /// The batch binds more than [`MAX_COMPLETION_BATCH_MEMBERS`] operations.
    TooManyMembers { members: usize },
    /// A member is of a kind a batch does not bind.
    UnbatchableKind { kind: crate::ResourceOperationKind },
    /// Its members' terminal records, with
    /// [`COMPLETION_BATCH_LEASE_RECORDS`], exceed the
    /// [`MAX_BATCH_COMPLETION_RECEIPTS`] a batch lease may reserve.
    TerminalRecords { needed: usize, cap: usize },
}

impl core::fmt::Display for CompletionBatchBudgetReasonV1 {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => write!(
                formatter,
                "a batch completion lease binds at least one operation"
            ),
            Self::TooManyMembers { members } => write!(
                formatter,
                "a batch completion lease binds at most {MAX_COMPLETION_BATCH_MEMBERS} operations, not {members}"
            ),
            Self::UnbatchableKind { kind } => write!(
                formatter,
                "a batch completion lease binds only credits, external outflows, losses, transfer starts, and terminal transfer dispositions, not {kind:?}"
            ),
            Self::TerminalRecords { needed, cap } => write!(
                formatter,
                "a batch completion lease needs {needed} terminal records for its members and its release, over the {cap} a batch lease may reserve"
            ),
        }
    }
}

/// The terminal records a batch completion lease binding `members` reserves,
/// which its recipe's `receipts` must equal: each member's
/// ([`CompletionBatchMemberV1::terminal_records`]) plus
/// [`COMPLETION_BATCH_LEASE_RECORDS`], within
/// [`MAX_BATCH_COMPLETION_RECEIPTS`]. Its single-step activation checks the
/// members' count, kinds, and terminal records exactly so. A pure function
/// of the members, so a host plans how to split a day's operations into
/// leases before it sends any; the closure reservations a
/// `CompleteTransfer` member declares are read from the root
/// ([`crate::ResourceState::demand_closure_reservations`]). The other
/// refusals of a batch (keys, quantities, targets, declared counts) are
/// [`EligibilityEnvelopeV1::bound_to_batch`]'s.
///
/// It answers for the record budget only. The activation also refuses a
/// lease whose completion units
/// ([`CompletionCapacityRecipeV1::batch_lease_units`]: 1,024 a reserved
/// record plus the recipe's other terms) pass its partition's guarantee or
/// burst maximum, or what the run budget has left, and a root with fewer
/// than the reservation plus 2 archive candidate slots never has room for
/// it. A host sizes its partitions for the largest batch it sends.
///
/// # Errors
///
/// The first [`CompletionBatchBudgetReasonV1`] the members meet.
pub fn batch_lease_can_fit(
    members: &[CompletionBatchMemberV1],
) -> Result<u16, CompletionBatchBudgetReasonV1> {
    if members.is_empty() {
        return Err(CompletionBatchBudgetReasonV1::Empty);
    }
    if members.len() > MAX_COMPLETION_BATCH_MEMBERS {
        return Err(CompletionBatchBudgetReasonV1::TooManyMembers {
            members: members.len(),
        });
    }
    let mut needed = COMPLETION_BATCH_LEASE_RECORDS;
    for member in members {
        let records =
            member
                .terminal_records()
                .ok_or(CompletionBatchBudgetReasonV1::UnbatchableKind {
                    kind: member.binding.kind,
                })?;
        needed = needed.saturating_add(records);
    }
    let cap = usize::from(MAX_BATCH_COMPLETION_RECEIPTS);
    if needed > cap {
        return Err(CompletionBatchBudgetReasonV1::TerminalRecords { needed, cap });
    }
    Ok(u16::try_from(needed).expect("within the batch receipt cap"))
}

/// One operation of a batch completion lease: the operation key it settles
/// under, what it is bound to ([`CompletionOperationBindingV1`]), and the
/// exact targets it locks, as its lease found them.
///
/// A batch lease of one holder authorizes each of its members once, at the
/// lease's eligibility time, each under its own operation key, with its own
/// outcome and completion receipt. A member may be a `Credit`, an
/// `ExternalOutflow`, a `Loss` (of account stock or of part of a transfer's
/// escrow), a `BeginTransfer`, or a `CompleteTransfer`. Its operation must
/// name exactly its `targets`, as a lease of one operation must name exactly
/// the targets its grant locks; an account or a transfer may be named at the
/// revision an earlier member left (see
/// [`EligibilityEnvelopeV1::operation_batch`]).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionBatchMemberV1 {
    pub operation_key: ResourceOperationKey,
    pub binding: CompletionOperationBindingV1,
    /// The member's exact targets as the lease found them, sorted and
    /// distinct: its account, allocation leg, demand, or transfer revisions
    /// and its evidence. No two members of a batch name the same external
    /// record, and together the members name exactly what the lease's grant
    /// locks.
    pub targets: Vec<CompletionLockedTargetV1>,
    /// For a `CompleteTransfer`: the reservations of the transfer's demand
    /// whose closure the member reserves room for, 2 records each, at least
    /// as many as the demand holds when the lease is taken
    /// ([`crate::ResourceState::demand_closure_reservations`]). A demand can
    /// gain reservations while the lease holds (an allocation pass reserves
    /// toward its remainder); a member whose demand would then close with
    /// more is refused alone at settlement, as `limit_exceeded`, before
    /// anything is written. The rejection is recorded under the member's key,
    /// which is spent; a `Release` of the batch frees the targets only
    /// released members name, so
    /// the transfer is then ended under another lease. 0 for every other
    /// kind, and omitted from the canonical encoding while 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub closure_reservations: u16,
    /// For a `BeginTransfer`: the intermediate links (legs or handoffs after
    /// its dispatch) its transfer may record while the lease holds it, 1
    /// record each, at most [`MAX_BATCH_MEMBER_INTERMEDIATE_LINKS`]. An
    /// intermediate advance past them is refused as `limit_exceeded` and
    /// measured as ordinary work, so it takes no lease's reserved room. 0
    /// for every other kind, and omitted from the canonical encoding while 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub intermediate_links: u16,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(value: &u16) -> bool {
    *value == 0
}

impl CompletionBatchMemberV1 {
    /// The member that settles under `operation_key` bound to `binding`,
    /// naming exactly `targets` (sorted and made distinct here), declaring
    /// no closure reservations and no intermediate links.
    #[must_use]
    pub fn new(
        operation_key: ResourceOperationKey,
        binding: CompletionOperationBindingV1,
        mut targets: Vec<CompletionLockedTargetV1>,
    ) -> Self {
        targets.sort();
        targets.dedup();
        Self {
            operation_key,
            binding,
            targets,
            closure_reservations: 0,
            intermediate_links: 0,
        }
    }

    /// This member, reserving the closure of `reservations` reservations of
    /// its transfer's demand ([`Self::closure_reservations`]).
    #[must_use]
    pub const fn with_closure_reservations(mut self, reservations: u16) -> Self {
        self.closure_reservations = reservations;
        self
    }

    /// This member, reserving `links` intermediate links of the transfer it
    /// starts ([`Self::intermediate_links`]).
    #[must_use]
    pub const fn with_intermediate_links(mut self, links: u16) -> Self {
        self.intermediate_links = links;
        self
    }

    /// The terminal records this member writes when it settles, which its
    /// lease reserves for it: its kind's
    /// ([`completion_batch_member_records`]), plus 2 for each closure
    /// reservation and 1 for each intermediate link it declares. `None` for
    /// a kind a batch does not bind.
    #[must_use]
    pub fn terminal_records(&self) -> Option<usize> {
        completion_batch_member_records(self.binding.kind).map(|records| {
            records
                .saturating_add(usize::from(self.closure_reservations).saturating_mul(2))
                .saturating_add(usize::from(self.intermediate_links))
        })
    }
}

/// Where a member of a batch completion lease stands once it is no longer
/// waiting to be redeemed ([`CompletionLeaseBookV1::batch_members`]).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionBatchMemberStateV1 {
    /// Its operation settled.
    Settled,
    /// Its `BeginTransfer` settled and the transfer it started is open: the
    /// lease stays until the transfer's terminal disposition, which settles
    /// the member.
    TransferOpen,
    /// A `Release` of the lease gave it up before it was redeemed.
    Released,
}

/// The record a resource target names, without its revision: the key under
/// which a batch lease follows it.
fn target_record(target: &CompletionLockedTargetV1) -> Option<(u8, &str)> {
    match target {
        CompletionLockedTargetV1::Account { id, .. } => Some((0, id.as_str())),
        CompletionLockedTargetV1::AllocationLeg { id, .. } => Some((1, id.as_str())),
        CompletionLockedTargetV1::Demand { id, .. } => Some((2, id.as_str())),
        CompletionLockedTargetV1::Transfer { id, .. } => Some((3, id.as_str())),
        CompletionLockedTargetV1::ExternalRecord { .. } => None,
    }
}

const fn target_revision(target: &CompletionLockedTargetV1) -> Option<ResourceRevision> {
    match target {
        CompletionLockedTargetV1::Account { revision, .. }
        | CompletionLockedTargetV1::AllocationLeg { revision, .. }
        | CompletionLockedTargetV1::Demand { revision, .. }
        | CompletionLockedTargetV1::Transfer { revision, .. } => Some(*revision),
        CompletionLockedTargetV1::ExternalRecord { .. } => None,
    }
}

/// Whether a batch lease follows the record `target` names to the revisions
/// its members produce: an account or a transfer.
const fn is_followed_kind(target: &CompletionLockedTargetV1) -> bool {
    matches!(
        target,
        CompletionLockedTargetV1::Account { .. } | CompletionLockedTargetV1::Transfer { .. }
    )
}

/// Refuses a batch lease whose grant does not lock exactly what its members
/// name together ([`CompletionBatchMemberV1::targets`]). `grant_targets` are
/// the targets the single-step lease's grant is to lock. A lease without a
/// batch passes.
pub(crate) fn validate_batch_targets(
    envelope: &EligibilityEnvelopeV1,
    grant_targets: &[CompletionLockedTargetV1],
) -> Result<(), ResourceError> {
    if envelope.operation_batch.is_empty() {
        return Ok(());
    }
    let named: BTreeSet<_> = envelope
        .operation_batch
        .iter()
        .flat_map(|member| member.targets.iter())
        .collect();
    let locked: BTreeSet<_> = grant_targets.iter().collect();
    if named != locked {
        return Err(ResourceError::InvalidDefinition(
            "a batch completion lease locks exactly the targets its members name".to_owned(),
        ));
    }
    Ok(())
}

/// The facts a completion lease was found eligible on. Its digest is stored
/// with the acquisition and carried by the activation certificate, so it
/// also binds the operation the lease authorizes ([`Self::operation_binding`]),
/// or the operations of a batch lease ([`Self::operation_batch`]).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EligibilityEnvelopeV1 {
    pub digest: String,
    pub exact_evidence: Vec<DomainRecordVersionRef>,
    pub demand_expiries: BTreeMap<String, SimTime>,
    pub protected_floor_revisions: BTreeSet<String>,
    pub capability_bindings: Vec<DomainRecordVersionRef>,
    pub route_evidence: Vec<DomainRecordVersionRef>,
    /// The operation the lease authorizes, when its issuer binds one
    /// ([`CompletionOperationBindingV1`]). An unbound envelope encodes, and
    /// digests, as it did before bindings existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_binding: Option<CompletionOperationBindingV1>,
    /// The operations a batch lease authorizes, stored in operation key
    /// order, when its issuer binds a batch ([`Self::bound_to_batch`]): 1 to
    /// [`MAX_COMPLETION_BATCH_MEMBERS`] members with distinct keys, whose
    /// terminal records the lease reserves exactly, up to
    /// [`MAX_BATCH_COMPLETION_RECEIPTS`] ([`batch_lease_can_fit`]), never
    /// beside [`Self::operation_binding`]. Omitted from the canonical
    /// encoding while empty, so an envelope without a batch encodes and
    /// digests as before.
    ///
    /// A batch lease is a lease of one holder whose only participant is the
    /// resource plugin. It authorizes each member once, at its eligibility
    /// time, under the member's own operation key, for an operation that
    /// names exactly the member's targets. A member's operation may name the
    /// revision of an account or a transfer the lease locked, as the lease
    /// found it, even after an earlier member of the batch has moved that
    /// record on: it settles against the record as the batch left it.
    ///
    /// Members settle in the order their operations settle (the order the
    /// plugin admits them, in a run its canonical ingress order), not in key
    /// order. So when stock or capacity runs short, the member that settles
    /// later is the one refused. An outcome keeps the digest of the request
    /// as sent; the revision a member settled against is not recorded.
    ///
    /// While a member is still to be redeemed, the lease's lock on such a
    /// record follows it to each revision its members produce, so another
    /// lease, a rescope, or a capacity change cannot take it in between.
    /// An operation that does not check lease locks (a protected floor
    /// install, a transfer advance or cancellation) may still move it; a
    /// later member naming it is then refused as stale. The lease completes
    /// when every member has settled (a `BeginTransfer` member once its
    /// transfer ends) or a `Release` gave it up. A member that was refused,
    /// or never sent, can no longer settle after the eligibility instant;
    /// the lease keeps its locks, the followed ones included, until the host
    /// releases it. A `Release` gives up at once every target only released
    /// members name; every other target the lease found stays locked until
    /// the lease completes, when the last transfer its members started ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operation_batch: Vec<CompletionBatchMemberV1>,
}

impl EligibilityEnvelopeV1 {
    pub fn new(
        exact_evidence: Vec<DomainRecordVersionRef>,
        demand_expiries: BTreeMap<String, SimTime>,
        protected_floor_revisions: BTreeSet<String>,
        capability_bindings: Vec<DomainRecordVersionRef>,
        route_evidence: Vec<DomainRecordVersionRef>,
    ) -> Result<Self, ResourceError> {
        let mut value = Self {
            digest: String::new(),
            exact_evidence,
            demand_expiries,
            protected_floor_revisions,
            capability_bindings,
            route_evidence,
            operation_binding: None,
            operation_batch: Vec::new(),
        };
        value.canonicalize();
        value.digest = value.computed_digest()?;
        Ok(value)
    }

    /// This envelope bound to the one operation its lease authorizes, with
    /// its digest recomputed.
    pub fn bound_to(
        mut self,
        binding: CompletionOperationBindingV1,
    ) -> Result<Self, ResourceError> {
        self.operation_binding = Some(binding);
        self.canonicalize();
        self.digest = self.computed_digest()?;
        Ok(self)
    }

    /// This envelope bound to the batch of operations its lease authorizes
    /// ([`Self::operation_batch`]), in operation key order, with its digest
    /// recomputed.
    ///
    /// # Errors
    ///
    /// [`ResourceError::InvalidDefinition`] for an envelope that already binds
    /// one operation, a key named twice, a key reserved for completion
    /// operations or consumption batch items, a zero quantity, a kind a
    /// batch does not bind, a member without targets, an external record
    /// two members name, or closure reservations or intermediate links
    /// declared by a member of another kind; [`ResourceError::LimitExceeded`]
    /// for no member, more than [`MAX_COMPLETION_BATCH_MEMBERS`], or more
    /// than [`MAX_BATCH_MEMBER_INTERMEDIATE_LINKS`] links. Whether the
    /// members' terminal records fit, and the lease's recipe reserves exactly
    /// them, is checked when it is taken ([`batch_lease_can_fit`]).
    pub fn bound_to_batch(
        mut self,
        members: Vec<CompletionBatchMemberV1>,
    ) -> Result<Self, ResourceError> {
        if members.is_empty() {
            return Err(ResourceError::LimitExceeded(
                "a batch completion lease binds at least one operation".to_owned(),
            ));
        }
        self.operation_batch = members;
        self.canonicalize();
        self.validate_batch()?;
        self.digest = self.computed_digest()?;
        Ok(self)
    }

    /// The member of this envelope's batch that settles under
    /// `operation_key`.
    #[must_use]
    pub fn batch_member(
        &self,
        operation_key: &ResourceOperationKey,
    ) -> Option<&CompletionBatchMemberV1> {
        self.operation_batch
            .binary_search_by(|member| member.operation_key.cmp(operation_key))
            .ok()
            .map(|index| &self.operation_batch[index])
    }

    fn canonicalize(&mut self) {
        self.exact_evidence.sort();
        self.exact_evidence.dedup();
        self.capability_bindings.sort();
        self.capability_bindings.dedup();
        self.route_evidence.sort();
        self.route_evidence.dedup();
        self.operation_batch
            .sort_by(|left, right| left.operation_key.cmp(&right.operation_key));
        for member in &mut self.operation_batch {
            member.targets.sort();
            member.targets.dedup();
        }
    }

    /// Checks the shape of the batch this envelope binds, if any.
    fn validate_batch(&self) -> Result<(), ResourceError> {
        if self.operation_batch.is_empty() {
            return Ok(());
        }
        if self.operation_binding.is_some() {
            return Err(ResourceError::InvalidDefinition(
                "an eligibility envelope binds one operation or a batch, not both".to_owned(),
            ));
        }
        if self.operation_batch.len() > MAX_COMPLETION_BATCH_MEMBERS {
            return Err(ResourceError::LimitExceeded(format!(
                "a batch completion lease binds at most {MAX_COMPLETION_BATCH_MEMBERS} operations"
            )));
        }
        if self
            .operation_batch
            .windows(2)
            .any(|pair| pair[0].operation_key == pair[1].operation_key)
        {
            return Err(ResourceError::InvalidDefinition(
                "a batch completion lease names an operation key twice".to_owned(),
            ));
        }
        let mut evidence = BTreeSet::new();
        for member in &self.operation_batch {
            if let Some(kind) = (completion_batch_member_records(member.binding.kind).is_none())
                .then_some(member.binding.kind)
            {
                return Err(ResourceError::InvalidDefinition(
                    CompletionBatchBudgetReasonV1::UnbatchableKind { kind }.to_string(),
                ));
            }
            if member.targets.is_empty() {
                return Err(ResourceError::InvalidDefinition(
                    "a batch completion lease member names its exact targets".to_owned(),
                ));
            }
            if member
                .targets
                .iter()
                .filter(|target| matches!(target, CompletionLockedTargetV1::ExternalRecord { .. }))
                .any(|target| !evidence.insert(target))
            {
                return Err(ResourceError::InvalidDefinition(
                    "two members of a batch completion lease name the same external record"
                        .to_owned(),
                ));
            }
            if member.binding.quantity == 0 {
                return Err(ResourceError::InvalidDefinition(
                    "a batch completion lease member moves a positive quantity".to_owned(),
                ));
            }
            if (member.closure_reservations > 0
                && member.binding.kind != crate::ResourceOperationKind::CompleteTransfer)
                || (member.intermediate_links > 0
                    && member.binding.kind != crate::ResourceOperationKind::BeginTransfer)
            {
                return Err(ResourceError::InvalidDefinition(
                    "only a batch member ending a transfer declares closure reservations, and only one starting a transfer declares intermediate links".to_owned(),
                ));
            }
            if member.intermediate_links > MAX_BATCH_MEMBER_INTERMEDIATE_LINKS {
                return Err(ResourceError::LimitExceeded(format!(
                    "a batch member's transfer records at most {MAX_BATCH_MEMBER_INTERMEDIATE_LINKS} intermediate links"
                )));
            }
            if crate::runtime::is_reserved_operation_key(member.operation_key.as_str()) {
                return Err(ResourceError::InvalidDefinition(
                    "a batch completion lease member names a reserved operation key".to_owned(),
                ));
            }
        }
        Ok(())
    }

    pub fn computed_digest(&self) -> Result<String, ResourceError> {
        let mut detached = self.clone();
        detached.digest.clear();
        canonical_digest("canwu.resource.eligibility-envelope.v1", &detached)
    }

    pub fn validate(&self) -> Result<(), ResourceError> {
        let mut canonical = self.clone();
        canonical.canonicalize();
        if canonical.exact_evidence != self.exact_evidence
            || canonical.capability_bindings != self.capability_bindings
            || canonical.route_evidence != self.route_evidence
            || canonical.operation_batch != self.operation_batch
            || self.digest != self.computed_digest()?
        {
            return Err(ResourceError::InvalidDefinition(
                "eligibility envelope is not canonical or has a forged digest".to_owned(),
            ));
        }
        self.validate_batch()
    }
}

/// The most partitions one run budget holds: every partition reserves at
/// least one pending slot ([`CompletionCapacityPartitionV1::reserved_pending_slots`]),
/// and the shared and reserved slots together are at most
/// [`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`].
pub const MAX_RUN_BUDGET_PARTITIONS: usize = MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL;

/// The most partitions one run budget revision retires and adds together
/// ([`crate::ResourceReviseRunBudgetRequestV1`]), which bounds the live
/// buckets one revision writes.
pub const MAX_RUN_BUDGET_REVISION_CHANGES: usize = 256;

/// The longest operation namespace a partition may name, in bytes.
pub const MAX_COMPLETION_OPERATION_NAMESPACE_BYTES: usize = 160;

/// The identity of one run budget partition, and of its admission epoch: an
/// authority and the operation namespace its leases take capacity from.
/// Ordered by authority, then namespace.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct CompletionPartitionKeyV1 {
    pub authority: KnowledgeHolderRef,
    pub operation_namespace: String,
}

impl CompletionPartitionKeyV1 {
    /// The key of `authority`'s partition for `operation_namespace`.
    #[must_use]
    pub fn new(authority: KnowledgeHolderRef, operation_namespace: impl Into<String>) -> Self {
        Self {
            authority,
            operation_namespace: operation_namespace.into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionCapacityPartitionV1 {
    pub authority: KnowledgeHolderRef,
    pub operation_namespace: String,
    pub guaranteed_units: u64,
    pub reserved_pending_slots: u16,
    pub maximum_burst_units: u64,
    pub request_token_capacity: u16,
    pub request_token_refill_minutes: u64,
    pub reacquire_cooldown_minutes: u64,
    pub root_acquisition_cap_per_sim_time: u16,
    pub guaranteed_max_wait_boundaries: u64,
}

impl CompletionCapacityPartitionV1 {
    /// The partition's identity: its authority and operation namespace.
    #[must_use]
    pub fn key(&self) -> CompletionPartitionKeyV1 {
        CompletionPartitionKeyV1::new(self.authority.clone(), self.operation_namespace.clone())
    }

    /// Whether this partition's identity is `key`.
    #[must_use]
    pub fn has_key(&self, key: &CompletionPartitionKeyV1) -> bool {
        self.authority == key.authority && self.operation_namespace == key.operation_namespace
    }

    pub fn validate(&self) -> Result<(), ResourceError> {
        if self.operation_namespace.is_empty()
            || self.operation_namespace.len() > MAX_COMPLETION_OPERATION_NAMESPACE_BYTES
            || self.reserved_pending_slots == 0
            || self.reserved_pending_slots > MAX_RESERVED_PENDING_SLOTS_PER_AUTHORITY
            || self.request_token_capacity == 0
            || self.request_token_capacity > MAX_REQUEST_TOKENS_PER_AUTHORITY
            || self.request_token_refill_minutes < REQUEST_TOKEN_REFILL_INTERVAL_MINUTES
            || self.reacquire_cooldown_minutes < MIN_REACQUIRE_COOLDOWN_MINUTES
            || self.root_acquisition_cap_per_sim_time == 0
            || self.root_acquisition_cap_per_sim_time
                > MAX_ROOT_ACQUISITIONS_PER_AUTHORITY_PER_SIM_TIME
            || self.guaranteed_max_wait_boundaries == 0
        {
            return Err(ResourceError::LimitExceeded(
                "completion capacity partition violates a V1 bound".to_owned(),
            ));
        }
        Ok(())
    }
}

/// The completion capacity of a run: global totals and one partition per
/// authority and operation namespace.
///
/// Its partitions are in ascending key order
/// ([`CompletionPartitionKeyV1`]); [`Self::seal`] sorts them. In the resource
/// root each partition, with its admission epoch, persists as a live record
/// of its own (`ResourceLiveRecordKeyV1::Partition`), so the root's
/// `run_budget` holds the attached partitions only: all of them in a whole
/// state, the ones a boundary attached in a partial one. Read one partition
/// with [`crate::ResourceState::partition`] rather than from `partitions`.
///
/// `semantic_digest` covers the header (`revision`, `total_completion_units`,
/// `shared_pending_slots`) under the domain `canwu.resource.run-budget.v2`,
/// not the partitions, so a partial budget checks it too.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunBudgetRevisionV1 {
    pub revision: ResourceRevision,
    pub total_completion_units: u64,
    pub shared_pending_slots: u16,
    pub partitions: Vec<CompletionCapacityPartitionV1>,
    pub semantic_digest: String,
}

/// The header a run budget's digest covers.
#[derive(Serialize)]
struct RunBudgetHeaderV2 {
    revision: ResourceRevision,
    total_completion_units: u64,
    shared_pending_slots: u16,
}

impl RunBudgetRevisionV1 {
    /// Checks the budget's totals, each partition it holds, their order, and
    /// the digest of its header. On the budget of a partial resource root,
    /// whose `partitions` hold the attached ones only, the totals are checked
    /// over those; the resource state checks them over every partition.
    pub fn validate(&self) -> Result<(), ResourceError> {
        if self.total_completion_units == 0
            || usize::from(self.shared_pending_slots) > MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
        {
            return Err(ResourceError::LimitExceeded(
                "run budget has invalid global completion capacity".to_owned(),
            ));
        }
        let mut reserved_slots = usize::from(self.shared_pending_slots);
        let mut guaranteed_units = 0_u64;
        let mut previous: Option<CompletionPartitionKeyV1> = None;
        for partition in &self.partitions {
            partition.validate()?;
            let key = partition.key();
            if previous.as_ref().is_some_and(|previous| previous >= &key) {
                return Err(ResourceError::InvalidDefinition(
                    "run budget partitions are duplicated or not in ascending key order".to_owned(),
                ));
            }
            previous = Some(key);
            reserved_slots = reserved_slots
                .checked_add(usize::from(partition.reserved_pending_slots))
                .ok_or(ResourceError::Overflow)?;
            guaranteed_units = guaranteed_units
                .checked_add(partition.guaranteed_units)
                .ok_or(ResourceError::Overflow)?;
        }
        if self.partitions.len() > MAX_RUN_BUDGET_PARTITIONS
            || reserved_slots > MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
            || guaranteed_units > self.total_completion_units
        {
            return Err(ResourceError::LimitExceeded(
                "run budget reserved slots or guaranteed units exceed the global pool".to_owned(),
            ));
        }
        if !self.semantic_digest.is_empty() && self.semantic_digest != self.header_digest()? {
            return Err(ResourceError::InvalidDefinition(
                "run budget semantic digest is invalid".to_owned(),
            ));
        }
        Ok(())
    }

    /// Sorts the partitions into key order, validates the budget, and sets
    /// its digest.
    pub fn seal(mut self) -> Result<Self, ResourceError> {
        self.semantic_digest.clear();
        self.partitions
            .sort_by_key(CompletionCapacityPartitionV1::key);
        self.validate()?;
        self.semantic_digest = self.header_digest()?;
        Ok(self)
    }

    /// The attached partition `key`, if this budget holds it.
    #[must_use]
    pub fn attached_partition(
        &self,
        key: &CompletionPartitionKeyV1,
    ) -> Option<&CompletionCapacityPartitionV1> {
        self.partitions
            .binary_search_by(|partition| {
                (&partition.authority, partition.operation_namespace.as_str())
                    .cmp(&(&key.authority, key.operation_namespace.as_str()))
            })
            .ok()
            .map(|index| &self.partitions[index])
    }

    pub(crate) fn header_digest(&self) -> Result<String, ResourceError> {
        canonical_digest(
            "canwu.resource.run-budget.v2",
            &RunBudgetHeaderV2 {
                revision: self.revision,
                total_completion_units: self.total_completion_units,
                shared_pending_slots: self.shared_pending_slots,
            },
        )
    }

    /// The slots the partitions this budget holds reserve.
    pub(crate) fn attached_reserved_slots(&self) -> usize {
        self.partitions
            .iter()
            .map(|partition| usize::from(partition.reserved_pending_slots))
            .sum()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionLeaseAcquisitionStateV1 {
    Requested,
    PartiallyGranted,
    FullyGranted,
    Preparing,
    PreparedAll,
    Activated,
    Aborting,
    Released,
    Expired,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionGrantStateV1 {
    Held,
    Prepared,
    Consumed,
    Completed,
    Released,
    Rejected,
    Expired,
}

/// Exact resource or external record version locked by one completion grant.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompletionLockedTargetV1 {
    Account {
        id: ResourceAccountId,
        revision: ResourceRevision,
    },
    AllocationLeg {
        id: ResourceAllocationLegId,
        revision: ResourceRevision,
    },
    Demand {
        id: ResourceDemandId,
        revision: ResourceRevision,
    },
    Transfer {
        id: ResourceTransferId,
        revision: ResourceRevision,
    },
    ExternalRecord {
        version: DomainRecordVersionRef,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionCapacityGrantV1 {
    pub id: CompletionCapacityGrantId,
    pub revision: ResourceRevision,
    pub acquisition: CompletionLeaseAcquisitionId,
    pub operation_key: ResourceOperationKey,
    pub owner_plugin: String,
    pub run_budget_revision: ResourceRevision,
    pub target_versions: Vec<CompletionLockedTargetV1>,
    pub recipe_digest: String,
    pub reserved_units: u64,
    pub expires_after_boundary: u64,
    pub activation_deadline_boundary: Option<u64>,
    pub state: CompletionGrantStateV1,
    pub rejection: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionLeaseAcquisitionV1 {
    pub id: CompletionLeaseAcquisitionId,
    pub revision: ResourceRevision,
    pub operation_key: ResourceOperationKey,
    pub holder: KnowledgeHolderRef,
    pub operation_namespace: String,
    pub eligibility_time: SimTime,
    pub eligibility_envelope: EligibilityEnvelopeV1,
    pub recipe: CompletionCapacityRecipeV1,
    pub recipe_digest: String,
    pub expected_participants: BTreeSet<String>,
    pub grants: BTreeMap<String, CompletionCapacityGrantId>,
    pub policy_class: CompletionPolicyClassV1,
    pub admitted_sequence: u64,
    pub fairness_round: u64,
    pub state: CompletionLeaseAcquisitionStateV1,
    pub blocker: Option<String>,
    pub refunded_units: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionLeaseActivationCertificateV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub acquisition_revision: ResourceRevision,
    pub operation_key: ResourceOperationKey,
    pub prepared_grants: Vec<(CompletionCapacityGrantId, ResourceRevision)>,
    pub locked_target_versions: Vec<CompletionLockedTargetV1>,
    pub recipe_digest: String,
    pub eligibility_time: SimTime,
    pub eligibility_envelope_digest: String,
    pub activation_boundary: u64,
    pub semantic_digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RequestCompletionLeaseV1 {
    pub id: CompletionLeaseAcquisitionId,
    pub operation_key: ResourceOperationKey,
    pub holder: KnowledgeHolderRef,
    pub operation_namespace: String,
    pub eligibility_time: SimTime,
    pub eligibility_envelope: EligibilityEnvelopeV1,
    pub recipe: CompletionCapacityRecipeV1,
    pub expected_participants: BTreeSet<String>,
    pub policy_class: CompletionPolicyClassV1,
}

/// One request that takes a completion lease from nothing to active.
///
/// It is the acquire, grant, prepare, and activate steps of a lease whose
/// only participant is the resource plugin. That means exactly this:
/// `lease.expected_participants` holds [`crate::PLUGIN_NAME`] and nothing
/// else. The one grant is owned by the resource plugin and locks every
/// target in `target_versions`. Participants are not derived from the
/// targets, so that grant may lock a record version another plugin owns, as
/// a resource grant may on the four-step path. A lease that names another
/// participant, or that another plugin coordinates, keeps the four-step
/// path.
///
/// The four steps run with the checks they have as separate operations, all
/// at `current_boundary`, and settle together or not at all. A domain
/// refusal is the operation's recorded rejection and leaves no acquisition,
/// grant, lock, or spent request token. The activation certificate equals
/// the one the four steps produce for the same `lease`, `grant_id`, and
/// `target_versions` when their activation runs at `current_boundary`.
///
/// Like every resource operation, its result must fit the budgets of the
/// root, measured on the result. A refused request needs room for its
/// outcome only; an applied one for its outcome, its receipt, and the
/// terminal records the lease reserves: [`MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE`],
/// or for a batch lease exactly what [`batch_lease_can_fit`] answers. A result that does not fit records nothing: the plugin skips
/// the packet with a [`crate::RESOURCE_INGRESS_SKIPPED_EVENT`], and the same
/// request settles when sent again once room returns.
///
/// The lease is active as soon as the request settles, and an active lease
/// never expires. Until the operation it authorizes completes it, or a
/// `Release` gives it up, it holds its target locks, its completion units,
/// and its reserved terminal records.
///
/// The acquisition identity is unique among the acquisitions in the root,
/// not for the run: a single step never resumes an acquisition the root
/// holds, and after a lease has left the root with its archived records the
/// four-step `Acquire`, whose operation key differs, can create a new
/// acquisition under the same identity.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SingleStepCompletionLeaseV1 {
    /// The acquisition, exactly as [`RequestCompletionLeaseV1`] names it for
    /// the four-step path.
    pub lease: RequestCompletionLeaseV1,
    /// Identity of the one grant, owned by the resource plugin.
    pub grant_id: CompletionCapacityGrantId,
    /// Every exact target the lease locks.
    pub target_versions: Vec<CompletionLockedTargetV1>,
    /// Boundary the grant's expiry is counted from and the certificate
    /// records as its activation boundary.
    pub current_boundary: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GrantCompletionCapacityV1 {
    pub grant_id: CompletionCapacityGrantId,
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_acquisition_revision: ResourceRevision,
    pub owner_plugin: String,
    pub target_versions: Vec<CompletionLockedTargetV1>,
    pub current_boundary: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PrepareCompletionCapacityV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_acquisition_revision: ResourceRevision,
    pub grant: CompletionCapacityGrantId,
    pub expected_grant_revision: ResourceRevision,
    pub current_boundary: u64,
    pub eligibility_envelope_digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AbortCompletionLeaseV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_revision: ResourceRevision,
    pub holder: KnowledgeHolderRef,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ActivateCompletionLeaseV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_acquisition_revision: ResourceRevision,
    pub grant: CompletionCapacityGrantId,
    pub expected_grant_revision: ResourceRevision,
    pub at: SimTime,
    pub current_boundary: u64,
    pub eligibility_envelope_digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExpireCompletionCapacityV1 {
    pub at: SimTime,
    pub current_boundary: u64,
    pub candidate_limit: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleaseCompletionCapacityV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_acquisition_revision: ResourceRevision,
    pub grant: CompletionCapacityGrantId,
    pub expected_grant_revision: ResourceRevision,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionLeaseReceiptActionV1 {
    Requested,
    Granted,
    Prepared,
    Rejected,
    Activated,
    Aborted,
    Expired,
    Released,
    Consumed,
    Completed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionLeaseReceiptV1 {
    pub sequence: u64,
    pub operation_key: ResourceOperationKey,
    pub acquisition: CompletionLeaseAcquisitionId,
    pub grant: Option<CompletionCapacityGrantId>,
    pub action: CompletionLeaseReceiptActionV1,
    pub state: CompletionLeaseAcquisitionStateV1,
    pub reserved_units: u64,
    pub refunded_units: u64,
    pub reason: Option<String>,
    pub semantic_digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AdmissionEpochV1 {
    pub at: SimTime,
    pub token_balance: u16,
    pub last_refill_minute: i64,
    pub next_eligible_minute: i64,
    pub root_acquisition_count: u16,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionLeaseStatusDtoV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub operation_key: ResourceOperationKey,
    pub state: CompletionLeaseAcquisitionStateV1,
    pub grant_states: BTreeMap<String, CompletionGrantStateV1>,
    pub exact_grant_versions: BTreeMap<String, ResourceRevision>,
    pub eligibility_time: SimTime,
    pub expiry_boundaries: BTreeMap<String, u64>,
    pub activation_deadlines: BTreeMap<String, u64>,
    pub blocker: Option<String>,
    pub refunded_units: u64,
    pub next_eligible_action: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompletionLeaseBookV1 {
    pub acquisitions: BTreeMap<CompletionLeaseAcquisitionId, CompletionLeaseAcquisitionV1>,
    pub grants: BTreeMap<CompletionCapacityGrantId, CompletionCapacityGrantV1>,
    #[serde(with = "completion_epoch_map")]
    pub epochs: BTreeMap<(KnowledgeHolderRef, String), AdmissionEpochV1>,
    pub certificates:
        BTreeMap<CompletionLeaseAcquisitionId, CompletionLeaseActivationCertificateV1>,
    #[serde(with = "completion_target_lock_map")]
    pub target_locks: BTreeMap<CompletionLockedTargetV1, CompletionCapacityGrantId>,
    pub expiry_due: BTreeMap<u64, BTreeSet<CompletionCapacityGrantId>>,
    pub receipts: BTreeMap<u64, CompletionLeaseReceiptV1>,
    pub reserved_units: u64,
    pub next_sequence: u64,
    /// For each batch lease the book holds
    /// ([`EligibilityEnvelopeV1::operation_batch`]), its members that are no
    /// longer waiting to be redeemed, by operation key. A member it does not
    /// list is still to be redeemed. Omitted from the canonical encoding
    /// while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub batch_members: BTreeMap<
        CompletionLeaseAcquisitionId,
        BTreeMap<ResourceOperationKey, CompletionBatchMemberStateV1>,
    >,
}

/// A resource-owned participant grant for a completion acquisition coordinated
/// by another plugin. The coordinator remains the sole writer of the
/// acquisition and activation certificate; this record is the resource
/// plugin's authoritative capacity reservation and exact-target lock.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExternalCompletionParticipantGrantV1 {
    pub coordinator_plugin: String,
    pub coordinator_source: DomainRecordVersionRef,
    pub coordinator_acquisition_revision: ResourceRevision,
    pub holder: KnowledgeHolderRef,
    pub operation_namespace: String,
    pub eligibility_time: SimTime,
    pub eligibility_envelope_digest: String,
    pub recipe: CompletionCapacityRecipeV1,
    pub policy_class: CompletionPolicyClassV1,
    pub grant: CompletionCapacityGrantV1,
    pub certificate: Option<CompletionLeaseActivationCertificateV1>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RequestExternalCompletionParticipantGrantV1 {
    pub coordinator_plugin: String,
    pub coordinator_source: DomainRecordVersionRef,
    pub coordinator_acquisition_revision: ResourceRevision,
    pub acquisition: CompletionLeaseAcquisitionId,
    pub operation_key: ResourceOperationKey,
    pub holder: KnowledgeHolderRef,
    pub operation_namespace: String,
    pub eligibility_time: SimTime,
    pub eligibility_envelope_digest: String,
    pub recipe: CompletionCapacityRecipeV1,
    pub policy_class: CompletionPolicyClassV1,
    /// Unique among the book's live participants (held, prepared, or
    /// consumed): reusing a live participant's id under another acquisition
    /// is refused as a recorded [`ResourceError::IdempotencyConflict`]. An
    /// ended participant's id may be reused.
    pub grant_id: CompletionCapacityGrantId,
    pub target_versions: Vec<CompletionLockedTargetV1>,
    pub current_boundary: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PrepareExternalCompletionParticipantGrantV1 {
    pub coordinator_source: DomainRecordVersionRef,
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_grant_revision: ResourceRevision,
    pub current_boundary: u64,
    pub eligibility_envelope_digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ConsumeExternalCompletionParticipantGrantV1 {
    pub coordinator_source: DomainRecordVersionRef,
    pub certificate: CompletionLeaseActivationCertificateV1,
    pub at: SimTime,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CompleteExternalCompletionParticipantGrantV1 {
    pub acquisition: CompletionLeaseAcquisitionId,
    pub operation_key: ResourceOperationKey,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleaseExternalCompletionParticipantGrantV1 {
    pub coordinator_source: DomainRecordVersionRef,
    pub acquisition: CompletionLeaseAcquisitionId,
    pub expected_grant_revision: ResourceRevision,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExpireExternalCompletionParticipantGrantsV1 {
    pub at: SimTime,
    pub current_boundary: u64,
    pub candidate_limit: usize,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExternalCompletionParticipantBookV1 {
    /// The live participants: held, prepared, or consumed. At most
    /// [`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`].
    pub grants: BTreeMap<CompletionLeaseAcquisitionId, ExternalCompletionParticipantGrantV1>,
    /// The participants that have ended: completed, released, expired, or
    /// rejected. A participant leaves [`Self::grants`] for this map in the
    /// operation that ends it, and leaves the root for the archive as a
    /// terminal record: once its reports settle it joins the archive queue
    /// ([`crate::ResourceState::terminal_archive_waiting`]) and becomes a hot
    /// archive candidate when the candidate room allows, at once when room
    /// is free. [`Self::participant`] reads both maps.
    #[serde(default)]
    pub terminal_grants:
        BTreeMap<CompletionLeaseAcquisitionId, ExternalCompletionParticipantGrantV1>,
    #[serde(with = "completion_target_lock_map")]
    pub target_locks: BTreeMap<CompletionLockedTargetV1, CompletionCapacityGrantId>,
    pub expiry_due: BTreeMap<u64, BTreeSet<CompletionLeaseAcquisitionId>>,
    pub reserved_units: u64,
}

impl ExternalCompletionParticipantBookV1 {
    /// The participant of `acquisition` the root holds: live, or ended
    /// ([`Self::terminal_grants`]) while it awaits its reports, waits in the
    /// archive queue, or is a hot archive candidate. `None` once the archive
    /// has taken it; [`crate::external_completion_participant_in_view`] also
    /// reads the archive.
    #[must_use]
    pub fn participant(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Option<&ExternalCompletionParticipantGrantV1> {
        self.grants
            .get(acquisition)
            .or_else(|| self.terminal_grants.get(acquisition))
    }

    /// The participant of `acquisition` that ended without completing:
    /// released, expired, or rejected. It is in [`Self::terminal_grants`]
    /// until the archive takes it.
    #[must_use]
    pub fn ended_without_completion(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Option<&ExternalCompletionParticipantGrantV1> {
        self.terminal_grants
            .get(acquisition)
            .filter(|value| value.grant.state != CompletionGrantStateV1::Completed)
    }

    /// The participant of `acquisition` unless it completed: live, or ended
    /// without completing (not every participant: a completed one is left
    /// out). Before ended participants moved out of [`Self::grants`] (0.28.0),
    /// this was what `grants` held; the plugin's readers that refuse an
    /// ended participant by its state read it here, so their refusals stay
    /// as they were. Other readers use [`Self::participant`] or
    /// [`Self::ended_without_completion`].
    #[must_use]
    pub(crate) fn live_or_ended(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Option<&ExternalCompletionParticipantGrantV1> {
        self.grants
            .get(acquisition)
            .or_else(|| self.ended_without_completion(acquisition))
    }

    /// Moves the participant of `acquisition`, which has just ended, from
    /// the live participants to the terminal ones.
    fn retire_ended(&mut self, acquisition: &CompletionLeaseAcquisitionId) {
        if let Some(participant) = self.grants.remove(acquisition) {
            self.terminal_grants
                .insert(acquisition.clone(), participant);
        }
    }

    /// Grants the external participant `request` names, taking its capacity
    /// from the partition of its holder and operation namespace in `budget`,
    /// which must hold every partition (a whole budget).
    ///
    /// A grant id is unique among the book's live participants (held,
    /// prepared, or consumed). A request that reuses a live participant's
    /// grant id under another acquisition is refused as a recorded
    /// [`ResourceError::IdempotencyConflict`]; an ended (released, expired,
    /// rejected, or completed) participant's grant id may be reused.
    pub fn grant(
        &mut self,
        budget: &RunBudgetRevisionV1,
        request: RequestExternalCompletionParticipantGrantV1,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        let partition = budget
            .attached_partition(&CompletionPartitionKeyV1::new(
                request.holder.clone(),
                request.operation_namespace.clone(),
            ))
            .cloned();
        self.grant_in(budget, partition.as_ref(), request)
    }

    /// [`Self::grant`] with the request's partition, `None` when the run
    /// budget holds none for it, resolved by the caller.
    pub(crate) fn grant_in(
        &mut self,
        budget: &RunBudgetRevisionV1,
        partition: Option<&CompletionCapacityPartitionV1>,
        request: RequestExternalCompletionParticipantGrantV1,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        budget.validate()?;
        request.recipe.validate()?;
        if request.coordinator_plugin.is_empty()
            || request.eligibility_envelope_digest.is_empty()
            || request.operation_namespace.is_empty()
            || request.target_versions.is_empty()
        {
            return Err(ResourceError::InvalidDefinition(
                "external completion participant request is incomplete".to_owned(),
            ));
        }
        let mut targets = request.target_versions.clone();
        targets.sort();
        targets.dedup();
        if targets != request.target_versions {
            return Err(ResourceError::InvalidDefinition(
                "external completion participant targets are not canonical".to_owned(),
            ));
        }
        let partition = partition.ok_or_else(|| {
            ResourceError::Authority(
                "external completion participant has no resource run-budget partition".to_owned(),
            )
        })?;
        let units = request.recipe.canonical_units()?;
        if (request.policy_class == CompletionPolicyClassV1::Guaranteed
            && units > partition.guaranteed_units)
            || (request.policy_class == CompletionPolicyClassV1::SharedBurst
                && units > partition.maximum_burst_units)
            || self
                .reserved_units
                .checked_add(units)
                .is_none_or(|total| total > budget.total_completion_units)
        {
            return Err(ResourceError::LimitExceeded(
                "external completion participant capacity is exhausted".to_owned(),
            ));
        }
        if let Some(existing) = self.grants.get(&request.acquisition) {
            if existing.coordinator_plugin == request.coordinator_plugin
                && existing.coordinator_source == request.coordinator_source
                && existing.coordinator_acquisition_revision
                    == request.coordinator_acquisition_revision
                && existing.holder == request.holder
                && existing.operation_namespace == request.operation_namespace
                && existing.eligibility_time == request.eligibility_time
                && existing.eligibility_envelope_digest == request.eligibility_envelope_digest
                && existing.recipe == request.recipe
                && existing.policy_class == request.policy_class
                && existing.grant.id == request.grant_id
                && existing.grant.operation_key == request.operation_key
                && existing.grant.target_versions == request.target_versions
            {
                return Ok(existing.clone());
            }
            return Err(ResourceError::IdempotencyConflict(
                "external completion acquisition was reused with changed participant data"
                    .to_owned(),
            ));
        }
        if self.terminal_grants.contains_key(&request.acquisition) {
            return Err(ResourceError::IdempotencyConflict(
                "external completion acquisition is already terminal".to_owned(),
            ));
        }
        // A grant id names one live participant of the book: a target lock
        // names its owner by grant id (E-69). An ended participant's id may
        // be reused.
        if self.grants.values().any(|value| {
            value.grant.id == request.grant_id && is_live_external_participant(value.grant.state)
        }) {
            return Err(ResourceError::IdempotencyConflict(
                "external completion grant id is already used by a live participant".to_owned(),
            ));
        }
        // `grants` holds only live participants: an ended one has left it
        // for `terminal_grants` (E-50), so the bound counts live work only.
        if self.grants.len() >= MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
            || self
                .grants
                .values()
                .filter(|value| {
                    value.holder == request.holder
                        && matches!(
                            value.grant.state,
                            CompletionGrantStateV1::Held
                                | CompletionGrantStateV1::Prepared
                                | CompletionGrantStateV1::Consumed
                        )
                })
                .count()
                >= MAX_PENDING_LEASE_ACQUISITIONS_PER_AUTHORITY
        {
            return Err(ResourceError::LimitExceeded(
                "external completion participant pending capacity is exhausted".to_owned(),
            ));
        }
        let recipe_digest = request.recipe.digest()?;
        let grant = CompletionCapacityGrantV1 {
            id: request.grant_id,
            revision: ResourceRevision::INITIAL,
            acquisition: request.acquisition.clone(),
            operation_key: request.operation_key,
            owner_plugin: crate::PLUGIN_NAME.to_owned(),
            run_budget_revision: budget.revision,
            target_versions: request.target_versions,
            recipe_digest,
            reserved_units: units,
            expires_after_boundary: request
                .current_boundary
                .checked_add(PREACTIVATION_LEASE_TTL_BOUNDARIES)
                .ok_or(ResourceError::Overflow)?,
            activation_deadline_boundary: None,
            state: CompletionGrantStateV1::Held,
            rejection: None,
        };
        let participant = ExternalCompletionParticipantGrantV1 {
            coordinator_plugin: request.coordinator_plugin,
            coordinator_source: request.coordinator_source,
            coordinator_acquisition_revision: request.coordinator_acquisition_revision,
            holder: request.holder,
            operation_namespace: request.operation_namespace,
            eligibility_time: request.eligibility_time,
            eligibility_envelope_digest: request.eligibility_envelope_digest,
            recipe: request.recipe,
            policy_class: request.policy_class,
            grant,
            certificate: None,
        };
        self.reserved_units = self
            .reserved_units
            .checked_add(units)
            .ok_or(ResourceError::Overflow)?;
        self.expiry_due
            .entry(participant.grant.expires_after_boundary)
            .or_default()
            .insert(request.acquisition.clone());
        self.grants.insert(request.acquisition, participant.clone());
        Ok(participant)
    }

    pub fn prepare(
        &mut self,
        request: PrepareExternalCompletionParticipantGrantV1,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        // An ended participant is refused as it was while it stayed in
        // `grants`: its state is not held.
        if self
            .ended_without_completion(&request.acquisition)
            .is_some()
        {
            return Err(ResourceError::VersionConflict(
                "external participant prepare exact grant, envelope, or activation window differs"
                    .to_owned(),
            ));
        }
        let snapshot = self
            .grants
            .get(&request.acquisition)
            .cloned()
            .ok_or_else(|| {
                ResourceError::NotFound("external participant grant is unavailable".to_owned())
            })?;
        if snapshot.grant.revision != request.expected_grant_revision
            || snapshot.grant.state != CompletionGrantStateV1::Held
            || snapshot.eligibility_envelope_digest != request.eligibility_envelope_digest
            || request
                .current_boundary
                .checked_add(ACTIVATION_GUARD_BOUNDARIES)
                .is_none_or(|guard| guard > snapshot.grant.expires_after_boundary)
        {
            return Err(ResourceError::VersionConflict(
                "external participant prepare exact grant, envelope, or activation window differs"
                    .to_owned(),
            ));
        }
        if snapshot
            .grant
            .target_versions
            .iter()
            .any(|target| self.target_locks.contains_key(target))
        {
            return Err(ResourceError::VersionConflict(
                "external participant target is already completion-locked".to_owned(),
            ));
        }
        for target in &snapshot.grant.target_versions {
            self.target_locks
                .insert(target.clone(), snapshot.grant.id.clone());
        }
        let participant = self
            .grants
            .get_mut(&request.acquisition)
            .expect("external participant grant was checked");
        participant.coordinator_source = request.coordinator_source;
        participant.grant.state = CompletionGrantStateV1::Prepared;
        participant.grant.activation_deadline_boundary = Some(
            participant
                .grant
                .expires_after_boundary
                .saturating_sub(ACTIVATION_GUARD_BOUNDARIES - 1),
        );
        participant.grant.revision = participant.grant.revision.next()?;
        Ok(participant.clone())
    }

    pub(crate) fn reject_prepare(
        &mut self,
        request: &PrepareExternalCompletionParticipantGrantV1,
        reason: &str,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        // An ended participant is refused as it was while it stayed in
        // `grants`: its state is not held (E-50).
        if self
            .ended_without_completion(&request.acquisition)
            .is_some()
        {
            return Err(ResourceError::VersionConflict(
                "external participant prepare rejection names a stale grant".to_owned(),
            ));
        }
        let participant = self.grants.get_mut(&request.acquisition).ok_or_else(|| {
            ResourceError::NotFound("external participant grant is unavailable".to_owned())
        })?;
        if participant.grant.revision != request.expected_grant_revision
            || participant.grant.state != CompletionGrantStateV1::Held
        {
            return Err(ResourceError::VersionConflict(
                "external participant prepare rejection names a stale grant".to_owned(),
            ));
        }
        participant.coordinator_source = request.coordinator_source.clone();
        participant.grant.state = CompletionGrantStateV1::Rejected;
        participant.grant.rejection = Some(reason.to_owned());
        participant.grant.revision = participant.grant.revision.next()?;
        self.reserved_units = self
            .reserved_units
            .checked_sub(participant.grant.reserved_units)
            .ok_or(ResourceError::Conservation(
                "external participant rejected completion units underflowed".to_owned(),
            ))?;
        let rejected = participant.clone();
        for acquisitions in self.expiry_due.values_mut() {
            acquisitions.remove(&request.acquisition);
        }
        self.expiry_due.retain(|_, values| !values.is_empty());
        self.retire_ended(&request.acquisition);
        Ok(rejected)
    }

    pub fn consume(
        &mut self,
        request: ConsumeExternalCompletionParticipantGrantV1,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        let mut detached = request.certificate.clone();
        let digest = std::mem::take(&mut detached.semantic_digest);
        if digest
            != canonical_digest(
                "canwu.resource.completion-activation-certificate.v1",
                &detached,
            )?
        {
            return Err(ResourceError::InvalidDefinition(
                "external participant certificate digest is invalid".to_owned(),
            ));
        }
        // An ended participant is refused as it was while it stayed in
        // `grants`: its state is not prepared.
        if self
            .ended_without_completion(&request.certificate.acquisition)
            .is_some()
        {
            return Err(ResourceError::VersionConflict(
                "external participant certificate does not bind the prepared resource grant"
                    .to_owned(),
            ));
        }
        let participant = self
            .grants
            .get_mut(&request.certificate.acquisition)
            .ok_or_else(|| {
                ResourceError::NotFound("external participant grant is unavailable".to_owned())
            })?;
        if participant.grant.state != CompletionGrantStateV1::Prepared
            || participant.grant.operation_key != request.certificate.operation_key
            || participant.eligibility_time != request.at
            || participant.eligibility_time != request.certificate.eligibility_time
            || participant.eligibility_envelope_digest
                != request.certificate.eligibility_envelope_digest
            || !request
                .certificate
                .prepared_grants
                .contains(&(participant.grant.id.clone(), participant.grant.revision))
            || participant.grant.target_versions.iter().any(|target| {
                self.target_locks.get(target) != Some(&participant.grant.id)
                    || !request.certificate.locked_target_versions.contains(target)
            })
        {
            return Err(ResourceError::VersionConflict(
                "external participant certificate does not bind the prepared resource grant"
                    .to_owned(),
            ));
        }
        participant.coordinator_source = request.coordinator_source;
        participant.certificate = Some(request.certificate);
        participant.grant.state = CompletionGrantStateV1::Consumed;
        participant.grant.revision = participant.grant.revision.next()?;
        for acquisitions in self.expiry_due.values_mut() {
            acquisitions.remove(&participant.grant.acquisition);
        }
        self.expiry_due.retain(|_, values| !values.is_empty());
        Ok(participant.clone())
    }

    pub fn complete(
        &mut self,
        request: &CompleteExternalCompletionParticipantGrantV1,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        if let Some(participant) = self.terminal_grants.get(&request.acquisition) {
            // An ended participant is refused as it was while it stayed in
            // `grants` (E-50).
            if participant.grant.state != CompletionGrantStateV1::Completed {
                if participant.grant.operation_key != request.operation_key {
                    return Err(ResourceError::IdempotencyConflict(
                        "external participant completion names another operation".to_owned(),
                    ));
                }
                return Err(ResourceError::InvalidLifecycle(
                    "external participant completion requires a consumed grant".to_owned(),
                ));
            }
            if participant.grant.operation_key == request.operation_key {
                return Ok(participant.clone());
            }
            return Err(ResourceError::IdempotencyConflict(
                "external participant completion names another terminal operation".to_owned(),
            ));
        }
        let participant = self.grants.get_mut(&request.acquisition).ok_or_else(|| {
            ResourceError::NotFound("external participant grant is unavailable".to_owned())
        })?;
        if participant.grant.operation_key != request.operation_key {
            return Err(ResourceError::IdempotencyConflict(
                "external participant completion names another operation".to_owned(),
            ));
        }
        if participant.grant.state != CompletionGrantStateV1::Consumed {
            return Err(ResourceError::InvalidLifecycle(
                "external participant completion requires a consumed grant".to_owned(),
            ));
        }
        participant.grant.state = CompletionGrantStateV1::Completed;
        participant.grant.revision = participant.grant.revision.next()?;
        self.reserved_units = self
            .reserved_units
            .checked_sub(participant.grant.reserved_units)
            .ok_or(ResourceError::Conservation(
                "external participant reserved completion units underflowed".to_owned(),
            ))?;
        remove_owned_target_locks(
            &mut self.target_locks,
            &participant.grant.id,
            &participant.grant.target_versions,
        );
        let completed = participant.clone();
        self.grants.remove(&request.acquisition);
        self.terminal_grants
            .insert(request.acquisition.clone(), completed.clone());
        Ok(completed)
    }

    pub fn release(
        &mut self,
        request: ReleaseExternalCompletionParticipantGrantV1,
    ) -> Result<ExternalCompletionParticipantGrantV1, ResourceError> {
        // A participant that has ended without completing no longer holds
        // units or locks, so releasing it changes nothing (E-67); it is
        // among the terminal participants (E-50).
        if let Some(ended) = self.ended_without_completion(&request.acquisition) {
            if ended.grant.revision != request.expected_grant_revision {
                return Err(ResourceError::VersionConflict(
                    "external participant release expected another grant revision".to_owned(),
                ));
            }
            return Ok(ended.clone());
        }
        let participant = self.grants.get_mut(&request.acquisition).ok_or_else(|| {
            ResourceError::NotFound("external participant grant is unavailable".to_owned())
        })?;
        // Only a prepared grant took locks; any other frees none (E-69).
        let took_locks = participant.grant.state == CompletionGrantStateV1::Prepared;
        if participant.grant.revision != request.expected_grant_revision {
            return Err(ResourceError::VersionConflict(
                "external participant release expected another grant revision".to_owned(),
            ));
        }
        if participant.grant.state == CompletionGrantStateV1::Consumed {
            return Err(ResourceError::InvalidLifecycle(
                "an activated external participant grant cannot be released".to_owned(),
            ));
        }
        // A terminal grant no longer holds units or locks, so releasing it
        // changes nothing. A rejected grant gave its units back when it was
        // rejected and keeps the rejection it recorded.
        if matches!(
            participant.grant.state,
            CompletionGrantStateV1::Released
                | CompletionGrantStateV1::Expired
                | CompletionGrantStateV1::Completed
                | CompletionGrantStateV1::Rejected
        ) {
            return Ok(participant.clone());
        }
        participant.coordinator_source = request.coordinator_source;
        participant.grant.state = CompletionGrantStateV1::Released;
        participant.grant.rejection = Some(request.reason);
        participant.grant.revision = participant.grant.revision.next()?;
        self.reserved_units = self
            .reserved_units
            .checked_sub(participant.grant.reserved_units)
            .ok_or(ResourceError::Conservation(
                "external participant reserved completion units underflowed".to_owned(),
            ))?;
        if took_locks {
            remove_owned_target_locks(
                &mut self.target_locks,
                &participant.grant.id,
                &participant.grant.target_versions,
            );
        }
        let released = participant.clone();
        for acquisitions in self.expiry_due.values_mut() {
            acquisitions.remove(&request.acquisition);
        }
        self.expiry_due.retain(|_, values| !values.is_empty());
        self.retire_ended(&request.acquisition);
        Ok(released)
    }

    pub fn expire(
        &mut self,
        request: &ExpireExternalCompletionParticipantGrantsV1,
    ) -> Result<Vec<CompletionLeaseAcquisitionId>, ResourceError> {
        if request.candidate_limit == 0
            || request.candidate_limit > MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
        {
            return Err(ResourceError::LimitExceeded(
                "external participant expiry candidate limit is invalid".to_owned(),
            ));
        }
        let candidates = self
            .expiry_due
            .range(..=request.current_boundary)
            .flat_map(|(_, values)| values.iter().cloned())
            .take(request.candidate_limit.saturating_add(1))
            .collect::<Vec<_>>();
        if candidates.len() > request.candidate_limit {
            return Err(ResourceError::LimitExceeded(
                "external participant expiry due-work budget was exceeded".to_owned(),
            ));
        }
        let mut expired = Vec::new();
        for acquisition in candidates {
            let participant = self.grants.get_mut(&acquisition).ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "external participant expiry index is orphaned".to_owned(),
                )
            })?;
            if request.at < participant.eligibility_time {
                return Err(ResourceError::VersionConflict(
                    "external participant expiry moved before eligibility time".to_owned(),
                ));
            }
            if !matches!(
                participant.grant.state,
                CompletionGrantStateV1::Held | CompletionGrantStateV1::Prepared
            ) {
                continue;
            }
            // A held grant never took locks, so it frees none (E-69).
            let took_locks = participant.grant.state == CompletionGrantStateV1::Prepared;
            participant.grant.state = CompletionGrantStateV1::Expired;
            participant.grant.revision = participant.grant.revision.next()?;
            self.reserved_units = self
                .reserved_units
                .checked_sub(participant.grant.reserved_units)
                .ok_or(ResourceError::Conservation(
                    "external participant reserved completion units underflowed".to_owned(),
                ))?;
            if took_locks {
                remove_owned_target_locks(
                    &mut self.target_locks,
                    &participant.grant.id,
                    &participant.grant.target_versions,
                );
            }
            expired.push(acquisition);
        }
        for values in self.expiry_due.values_mut() {
            values.retain(|acquisition| !expired.contains(acquisition));
        }
        self.expiry_due.retain(|_, values| !values.is_empty());
        for acquisition in &expired {
            self.retire_ended(acquisition);
        }
        Ok(expired)
    }

    pub fn validate(&self, budget: &RunBudgetRevisionV1) -> Result<(), ResourceError> {
        budget.validate()?;
        if self
            .terminal_grants
            .keys()
            .any(|acquisition| self.grants.contains_key(acquisition))
        {
            return Err(ResourceError::InvalidDefinition(
                "external completion participant is both active and terminal".to_owned(),
            ));
        }
        let mut reserved = 0_u64;
        for (acquisition, participant) in &self.grants {
            participant.recipe.validate()?;
            // A grant admitted under an earlier budget revision stays valid.
            if acquisition != &participant.grant.acquisition
                || participant.grant.owner_plugin != crate::PLUGIN_NAME
                || participant.grant.run_budget_revision > budget.revision
                || participant.grant.recipe_digest != participant.recipe.digest()?
                || participant.eligibility_envelope_digest.is_empty()
            {
                return Err(ResourceError::InvalidDefinition(
                    "external completion participant grant closure is invalid".to_owned(),
                ));
            }
            // An ended participant leaves `grants` in the operation that
            // ends it (E-50).
            if !is_live_external_participant(participant.grant.state) {
                return Err(ResourceError::InvalidDefinition(
                    "an ended external completion participant is still among the live ones"
                        .to_owned(),
                ));
            }
            reserved = reserved
                .checked_add(participant.grant.reserved_units)
                .ok_or(ResourceError::Overflow)?;
            if participant.grant.state == CompletionGrantStateV1::Consumed
                && participant.certificate.is_none()
            {
                return Err(ResourceError::InvalidDefinition(
                    "consumed external participant grant lost its coordinator certificate"
                        .to_owned(),
                ));
            }
        }
        for (acquisition, participant) in &self.terminal_grants {
            participant.recipe.validate()?;
            // A completed participant was consumed under its coordinator's
            // certificate; one that ended without completing never was,
            // since a consumed grant can only complete.
            let ending_is_valid = match participant.grant.state {
                CompletionGrantStateV1::Completed => participant.certificate.is_some(),
                CompletionGrantStateV1::Released
                | CompletionGrantStateV1::Expired
                | CompletionGrantStateV1::Rejected => participant.certificate.is_none(),
                CompletionGrantStateV1::Held
                | CompletionGrantStateV1::Prepared
                | CompletionGrantStateV1::Consumed => false,
            };
            if acquisition != &participant.grant.acquisition
                || participant.grant.owner_plugin != crate::PLUGIN_NAME
                || participant.grant.run_budget_revision > budget.revision
                || participant.grant.recipe_digest != participant.recipe.digest()?
                || participant.eligibility_envelope_digest.is_empty()
                || !ending_is_valid
                || self
                    .expiry_due
                    .values()
                    .any(|values| values.contains(acquisition))
            {
                return Err(ResourceError::InvalidDefinition(
                    "terminal external completion participant grant is invalid".to_owned(),
                ));
            }
        }
        if reserved != self.reserved_units
            || self
                .reserved_units
                .checked_add(0)
                .is_none_or(|value| value > budget.total_completion_units)
        {
            return Err(ResourceError::Conservation(
                "external participant completion reserve does not reconcile".to_owned(),
            ));
        }
        // `grant_in` keeps a grant id unique among the live participants;
        // an ended participant may share the id of a later one.
        let mut live_ids = BTreeSet::new();
        if self
            .grants
            .values()
            .filter(|value| is_live_external_participant(value.grant.state))
            .any(|value| !live_ids.insert(&value.grant.id))
        {
            return Err(ResourceError::InvalidDefinition(
                "two live external participants share a grant id".to_owned(),
            ));
        }
        let holds_locks = |state: CompletionGrantStateV1| {
            matches!(
                state,
                CompletionGrantStateV1::Prepared | CompletionGrantStateV1::Consumed
            )
        };
        for (target, grant_id) in &self.target_locks {
            let participant = self
                .grants
                .values()
                .find(|value| &value.grant.id == grant_id && holds_locks(value.grant.state))
                .ok_or_else(|| {
                    ResourceError::InvalidDefinition(
                        "external participant target lock is orphaned".to_owned(),
                    )
                })?;
            if !participant.grant.target_versions.contains(target) {
                return Err(ResourceError::InvalidDefinition(
                    "external participant target lock is invalid".to_owned(),
                ));
            }
        }
        // A prepared grant took an exact lock on every target. Its grant id
        // is unique among the live participants, and a grant frees locks
        // only when it prepared and only those it owns, so only its own
        // completion, release, or expiry gives them up. Consumption requires
        // every lock, and nothing frees one before completion.
        for participant in self
            .grants
            .values()
            .filter(|value| holds_locks(value.grant.state))
        {
            if participant
                .grant
                .target_versions
                .iter()
                .any(|target| self.target_locks.get(target) != Some(&participant.grant.id))
            {
                return Err(ResourceError::InvalidDefinition(
                    "prepared or consumed external participant grant is missing an exact target lock"
                        .to_owned(),
                ));
            }
        }
        Ok(())
    }
}

impl Default for CompletionLeaseBookV1 {
    fn default() -> Self {
        Self {
            acquisitions: BTreeMap::new(),
            grants: BTreeMap::new(),
            epochs: BTreeMap::new(),
            certificates: BTreeMap::new(),
            target_locks: BTreeMap::new(),
            expiry_due: BTreeMap::new(),
            receipts: BTreeMap::new(),
            reserved_units: 0,
            next_sequence: 1,
            batch_members: BTreeMap::new(),
        }
    }
}

impl CompletionLeaseBookV1 {
    /// Whether the book holds `acquisition` and it binds a batch
    /// ([`EligibilityEnvelopeV1::operation_batch`]).
    #[must_use]
    pub fn is_batch(&self, acquisition: &CompletionLeaseAcquisitionId) -> bool {
        self.acquisitions
            .get(acquisition)
            .is_some_and(|value| !value.eligibility_envelope.operation_batch.is_empty())
    }

    /// Where the batch member of `acquisition` that settles under
    /// `operation_key` stands: `None` while it is still to be redeemed, or
    /// when the book holds no such member.
    #[must_use]
    pub fn batch_member_state(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
        operation_key: &ResourceOperationKey,
    ) -> Option<CompletionBatchMemberStateV1> {
        self.batch_members
            .get(acquisition)
            .and_then(|members| members.get(operation_key))
            .copied()
    }

    /// The terminal records the batch lease `acquisition` still holds room
    /// for: the declared records
    /// ([`CompletionBatchMemberV1::terminal_records`]) of each member still
    /// to be redeemed, those of each member whose transfer is open less the
    /// start's outcome it wrote when it settled, nothing for a member that
    /// settled or was released, and [`COMPLETION_BATCH_LEASE_RECORDS`] for a
    /// closing `Release` until the lease ends. Before a member is redeemed
    /// this is the recipe's `receipts` ([`batch_lease_can_fit`]); it falls as
    /// members settle and never rises. `None` for a lease that binds no
    /// batch, or a member of a kind a batch does not bind.
    ///
    /// It reads only `acquisitions` and `batch_members`, which the live root
    /// holds whole, so a live root, a grafted root, and a restored whole root
    /// count alike.
    #[must_use]
    pub(crate) fn batch_reserved_records(
        &self,
        acquisition: &CompletionLeaseAcquisitionV1,
    ) -> Option<usize> {
        let members = &acquisition.eligibility_envelope.operation_batch;
        if members.is_empty() {
            return None;
        }
        let states = self.batch_members.get(&acquisition.id);
        members
            .iter()
            .try_fold(COMPLETION_BATCH_LEASE_RECORDS, |total, member| {
                let declared = member.terminal_records()?;
                let held = match states.and_then(|states| states.get(&member.operation_key)) {
                    None => declared,
                    Some(CompletionBatchMemberStateV1::TransferOpen) => declared.saturating_sub(1),
                    Some(
                        CompletionBatchMemberStateV1::Settled
                        | CompletionBatchMemberStateV1::Released,
                    ) => 0,
                };
                Some(total.saturating_add(held))
            })
    }

    /// Whether a member of the batch lease `acquisition` is still to be
    /// redeemed.
    fn batch_awaits_redemption(&self, acquisition: &CompletionLeaseAcquisitionId) -> bool {
        let Some(value) = self.acquisitions.get(acquisition) else {
            return false;
        };
        let ended = self.batch_members.get(acquisition).map_or(0, BTreeMap::len);
        value.eligibility_envelope.operation_batch.len() > ended
    }

    /// The resource plugin's grant of `acquisition`.
    fn resource_grant_of(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Result<CompletionCapacityGrantId, ResourceError> {
        self.acquisitions
            .get(acquisition)
            .ok_or_else(|| {
                ResourceError::NotFound("completion acquisition is unavailable".to_owned())
            })?
            .grants
            .get(crate::PLUGIN_NAME)
            .cloned()
            .ok_or_else(|| {
                ResourceError::NotFound(
                    "completion acquisition has no authoritative resource grant".to_owned(),
                )
            })
    }

    /// Redeems the member of the batch lease `certificate` certifies that
    /// settles under `operation_key`, for the operation `redeemed` (its kind,
    /// disposition, and quantity), whose exact targets are `required_targets`.
    /// Returns the lease's resource grant.
    ///
    /// The certificate must be the persisted one of an active lease, used at
    /// its eligibility time; the member must exist, admit the operation, and
    /// not have been redeemed or released; and every target the operation
    /// names must be one the grant locks now: a target the lease found, or a
    /// later revision it followed. The grant becomes `Consumed` with its
    /// first member, and stays so until the lease completes.
    pub(crate) fn redeem_batch_member(
        &mut self,
        certificate: &CompletionLeaseActivationCertificateV1,
        at: SimTime,
        operation_key: &ResourceOperationKey,
        required_targets: &[CompletionLockedTargetV1],
        redeemed: CompletionOperationBindingV1,
    ) -> Result<CompletionCapacityGrantId, ResourceError> {
        let mut detached = certificate.clone();
        let recorded = std::mem::take(&mut detached.semantic_digest);
        if recorded
            != canonical_digest(
                "canwu.resource.completion-activation-certificate.v1",
                &detached,
            )?
        {
            return Err(ResourceError::InvalidDefinition(
                "completion activation certificate digest is invalid".to_owned(),
            ));
        }
        if self.certificates.get(&certificate.acquisition) != Some(certificate)
            || certificate.eligibility_time != at
        {
            return Err(ResourceError::VersionConflict(
                "completion certificate is not the authoritative persisted same-time version"
                    .to_owned(),
            ));
        }
        let acquisition = self
            .acquisitions
            .get(&certificate.acquisition)
            .ok_or_else(|| {
                ResourceError::NotFound("completion acquisition is unavailable".to_owned())
            })?;
        if acquisition.state != CompletionLeaseAcquisitionStateV1::Activated
            || acquisition.revision != certificate.acquisition_revision
            || acquisition.eligibility_envelope.digest != certificate.eligibility_envelope_digest
        {
            return Err(ResourceError::VersionConflict(
                "completion certificate no longer binds the authoritative acquisition".to_owned(),
            ));
        }
        let member = acquisition
            .eligibility_envelope
            .batch_member(operation_key)
            .ok_or_else(|| {
                ResourceError::Authority(
                    "the operation is not a member of its batch completion lease".to_owned(),
                )
            })?;
        if !member
            .binding
            .admits(redeemed.kind, redeemed.disposition, Some(redeemed.quantity))
        {
            return Err(crate::runtime::lease_bound_elsewhere());
        }
        if self
            .batch_member_state(&certificate.acquisition, operation_key)
            .is_some()
        {
            return Err(ResourceError::IdempotencyConflict(
                "the batch completion lease member was already redeemed or released".to_owned(),
            ));
        }
        let grant_id = self.resource_grant_of(&certificate.acquisition)?;
        let grant = self
            .grants
            .get(&grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if grant.acquisition != certificate.acquisition
            || grant.operation_key != certificate.operation_key
            || !certificate
                .prepared_grants
                .iter()
                .any(|(prepared, _)| prepared == &grant_id)
            || !matches!(
                grant.state,
                CompletionGrantStateV1::Prepared | CompletionGrantStateV1::Consumed
            )
        {
            return Err(ResourceError::VersionConflict(
                "completion certificate does not bind the exact prepared grant".to_owned(),
            ));
        }
        if required_targets.is_empty()
            || required_targets.iter().any(|target| {
                !grant.target_versions.contains(target)
                    || self.target_locks.get(target) != Some(&grant_id)
            })
        {
            return Err(ResourceError::Authority(
                "the batch completion lease does not lock every target of its member operation"
                    .to_owned(),
            ));
        }
        // The operation names exactly the member's targets, an account or a
        // transfer perhaps at a revision the lease followed it to: mapped
        // back to the revision the lease found, they are the member's.
        let found = &certificate.locked_target_versions;
        let named: BTreeSet<CompletionLockedTargetV1> = required_targets
            .iter()
            .map(|target| {
                if is_followed_kind(target) {
                    found
                        .iter()
                        .find(|candidate| target_record(candidate) == target_record(target))
                        .cloned()
                        .unwrap_or_else(|| target.clone())
                } else {
                    target.clone()
                }
            })
            .collect();
        if !named.iter().eq(member.targets.iter()) {
            return Err(ResourceError::Authority(
                "the operation does not name exactly the targets of its batch completion lease member"
                    .to_owned(),
            ));
        }
        let state = if redeemed.kind == crate::ResourceOperationKind::BeginTransfer {
            CompletionBatchMemberStateV1::TransferOpen
        } else {
            CompletionBatchMemberStateV1::Settled
        };
        let grant = self
            .grants
            .get_mut(&grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if grant.state == CompletionGrantStateV1::Prepared {
            grant.state = CompletionGrantStateV1::Consumed;
            grant.revision = grant.revision.next()?;
        }
        self.batch_members
            .entry(certificate.acquisition.clone())
            .or_default()
            .insert(operation_key.clone(), state);
        Ok(grant_id)
    }

    /// Moves the locks of the active batch lease `acquisition` after one of
    /// its members settled. `current` holds the revisions the member left of
    /// the accounts and transfers it named.
    ///
    /// While a member is still to be redeemed, the grant also locks each of
    /// those revisions it does not lock yet, so nothing outside the batch
    /// changes the record before the next member. Once none is, the grant
    /// gives up every revision it followed and keeps exactly the targets the
    /// lease found, as a lease of one operation does.
    pub(crate) fn follow_batch_targets(
        &mut self,
        acquisition: &CompletionLeaseAcquisitionId,
        current: &[CompletionLockedTargetV1],
    ) -> Result<(), ResourceError> {
        if self
            .acquisitions
            .get(acquisition)
            .is_none_or(|value| value.state != CompletionLeaseAcquisitionStateV1::Activated)
        {
            return Ok(());
        }
        let grant_id = self.resource_grant_of(acquisition)?;
        let awaits = self.batch_awaits_redemption(acquisition);
        let found: BTreeSet<CompletionLockedTargetV1> = self
            .certificates
            .get(acquisition)
            .ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "an active batch completion lease lost its certificate".to_owned(),
                )
            })?
            .locked_target_versions
            .iter()
            .cloned()
            .collect();
        let grant = self
            .grants
            .get_mut(&grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if awaits {
            for target in current {
                if target_record(target).is_none() || grant.target_versions.contains(target) {
                    continue;
                }
                if self
                    .target_locks
                    .get(target)
                    .is_some_and(|owner| owner != &grant_id)
                {
                    return Err(ResourceError::InvalidDefinition(
                        "a revision a batch completion lease follows is locked by another grant"
                            .to_owned(),
                    ));
                }
                grant.target_versions.push(target.clone());
                self.target_locks.insert(target.clone(), grant_id.clone());
            }
            grant.target_versions.sort();
        } else {
            let followed: Vec<_> = grant
                .target_versions
                .iter()
                .filter(|target| !found.contains(*target))
                .cloned()
                .collect();
            grant
                .target_versions
                .retain(|target| found.contains(target));
            remove_owned_target_locks(&mut self.target_locks, &grant_id, &followed);
        }
        Ok(())
    }

    /// The latest revision the batch lease `acquisition` locks of the record
    /// `found` names, when `found` is a target the lease found: the revision
    /// an operation that names `found` settles against. `None` for any other
    /// target or lease.
    #[must_use]
    pub(crate) fn batch_followed_revision(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
        found: &CompletionLockedTargetV1,
    ) -> Option<ResourceRevision> {
        let record = target_record(found)?;
        if !self.is_batch(acquisition)
            || !self
                .certificates
                .get(acquisition)
                .is_some_and(|certificate| certificate.locked_target_versions.contains(found))
        {
            return None;
        }
        let grant = self
            .grants
            .get(&self.resource_grant_of(acquisition).ok()?)?;
        grant
            .target_versions
            .iter()
            .filter(|held| target_record(held) == Some(record))
            .filter_map(target_revision)
            .max()
    }

    /// Settles the `BeginTransfer` member of the batch lease `acquisition`
    /// that settled under `operation_key`: its transfer has ended.
    pub(crate) fn end_batch_transfer(
        &mut self,
        acquisition: &CompletionLeaseAcquisitionId,
        operation_key: &ResourceOperationKey,
    ) -> Result<(), ResourceError> {
        let state = self
            .batch_members
            .get_mut(acquisition)
            .and_then(|members| members.get_mut(operation_key))
            .ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "a transfer started under a batch completion lease is not one of its members"
                        .to_owned(),
                )
            })?;
        if *state != CompletionBatchMemberStateV1::TransferOpen {
            return Err(ResourceError::InvalidDefinition(
                "a transfer started under a batch completion lease ended twice".to_owned(),
            ));
        }
        *state = CompletionBatchMemberStateV1::Settled;
        Ok(())
    }

    /// Completes the active batch lease `acquisition` once every member has
    /// settled or was released: its grant completes, gives back its units and
    /// every lock, and the lease is released. Returns whether it completed
    /// now.
    pub(crate) fn finish_batch_if_closed(
        &mut self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Result<bool, ResourceError> {
        let Some(value) = self.acquisitions.get(acquisition) else {
            return Ok(false);
        };
        if value.state != CompletionLeaseAcquisitionStateV1::Activated {
            return Ok(false);
        }
        let states = self.batch_members.get(acquisition);
        let closed = value
            .eligibility_envelope
            .operation_batch
            .iter()
            .all(|member| {
                states
                    .and_then(|states| states.get(&member.operation_key))
                    .is_some_and(|state| *state != CompletionBatchMemberStateV1::TransferOpen)
            });
        if !closed {
            return Ok(false);
        }
        let grant_id = self.resource_grant_of(acquisition)?;
        self.complete_grant(acquisition, &grant_id)?;
        Ok(true)
    }

    /// A `Release` of the batch lease `request.acquisition` after some of its
    /// members were redeemed: every member still to be redeemed is given up,
    /// the grant keeps only the targets the lease found that a member not
    /// given up names (the others are free at once), and the lease
    /// completes unless a transfer one of its members started is still open,
    /// in which case it completes when the last such transfer ends. Returns
    /// whether it completed now. A batch lease none of whose members was
    /// redeemed is released as any other ([`Self::release_capacity`]).
    pub(crate) fn release_batch(
        &mut self,
        request: &ReleaseCompletionCapacityV1,
    ) -> Result<bool, ResourceError> {
        let acquisition = self.acquisitions.get(&request.acquisition).ok_or_else(|| {
            ResourceError::NotFound("completion acquisition is unavailable".to_owned())
        })?;
        let grant = self
            .grants
            .get(&request.grant)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if acquisition.revision != request.expected_acquisition_revision
            || grant.revision != request.expected_grant_revision
            || grant.acquisition != request.acquisition
        {
            return Err(ResourceError::VersionConflict(
                "completion release exact acquisition or grant differs".to_owned(),
            ));
        }
        if grant.state != CompletionGrantStateV1::Consumed
            || acquisition.state != CompletionLeaseAcquisitionStateV1::Activated
        {
            self.release_capacity(request)?;
            return Ok(false);
        }
        let pending: Vec<_> = acquisition
            .eligibility_envelope
            .operation_batch
            .iter()
            .map(|member| member.operation_key.clone())
            .filter(|key| self.batch_member_state(&request.acquisition, key).is_none())
            .collect();
        let states = self
            .batch_members
            .entry(request.acquisition.clone())
            .or_default();
        for key in pending {
            states.insert(key, CompletionBatchMemberStateV1::Released);
        }
        self.follow_batch_targets(&request.acquisition, &[])?;
        self.drop_released_targets(&request.acquisition)?;
        self.finish_batch_if_closed(&request.acquisition)
    }

    /// The found targets of the batch lease `acquisition` that only released
    /// members name, which no member can redeem any more.
    fn released_only_targets(
        &self,
        acquisition: &CompletionLeaseAcquisitionV1,
    ) -> BTreeSet<CompletionLockedTargetV1> {
        let states = self.batch_members.get(&acquisition.id);
        let released = |member: &CompletionBatchMemberV1| {
            states.and_then(|states| states.get(&member.operation_key))
                == Some(&CompletionBatchMemberStateV1::Released)
        };
        let kept: BTreeSet<_> = acquisition
            .eligibility_envelope
            .operation_batch
            .iter()
            .filter(|member| !released(member))
            .flat_map(|member| member.targets.iter())
            .collect();
        acquisition
            .eligibility_envelope
            .operation_batch
            .iter()
            .filter(|member| released(member))
            .flat_map(|member| member.targets.iter())
            .filter(|target| !kept.contains(target))
            .cloned()
            .collect()
    }

    /// Gives up the locks of the batch lease `acquisition` on the targets
    /// only its released members name, so another lease may take them at
    /// once, while a transfer a member started keeps the lease active.
    fn drop_released_targets(
        &mut self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Result<(), ResourceError> {
        let Some(value) = self.acquisitions.get(acquisition) else {
            return Ok(());
        };
        let dropped: Vec<_> = self.released_only_targets(value).into_iter().collect();
        if dropped.is_empty() {
            return Ok(());
        }
        let grant_id = self.resource_grant_of(acquisition)?;
        let grant = self
            .grants
            .get_mut(&grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        grant
            .target_versions
            .retain(|target| !dropped.contains(target));
        remove_owned_target_locks(&mut self.target_locks, &grant_id, &dropped);
        Ok(())
    }
    /// Admits the acquisition `request` names under the partition of its
    /// holder and operation namespace in `budget`, which must hold every
    /// partition (a whole budget), and starts or advances that partition's
    /// admission epoch.
    pub fn request_acquisition(
        &mut self,
        budget: &RunBudgetRevisionV1,
        request: RequestCompletionLeaseV1,
    ) -> Result<CompletionLeaseAcquisitionV1, ResourceError> {
        let partition = budget
            .attached_partition(&CompletionPartitionKeyV1::new(
                request.holder.clone(),
                request.operation_namespace.clone(),
            ))
            .cloned();
        let configured_pending =
            usize::from(budget.shared_pending_slots) + budget.attached_reserved_slots();
        self.request_acquisition_in(budget, partition.as_ref(), configured_pending, request)
    }

    /// [`Self::request_acquisition`] with the request's partition (`None`
    /// when the run budget holds none for it) and the budget's configured
    /// pending slots (shared and every partition's reserved ones), resolved
    /// by the caller, which may hold only part of the budget.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn request_acquisition_in(
        &mut self,
        budget: &RunBudgetRevisionV1,
        partition: Option<&CompletionCapacityPartitionV1>,
        configured_pending: usize,
        request: RequestCompletionLeaseV1,
    ) -> Result<CompletionLeaseAcquisitionV1, ResourceError> {
        budget.validate()?;
        request.eligibility_envelope.validate()?;
        request.recipe.validate_for(&request.eligibility_envelope)?;
        if request.expected_participants.is_empty()
            || request.expected_participants.len() > MAX_GRANTS_PER_ACQUISITION
        {
            return Err(ResourceError::LimitExceeded(
                "completion lease participant count is invalid".to_owned(),
            ));
        }
        validate_batch_lease(&request)?;
        let recipe_digest = request.recipe.digest()?;
        if let Some(existing) = self.acquisitions.get(&request.id) {
            if existing.operation_key == request.operation_key
                && existing.holder == request.holder
                && existing.operation_namespace == request.operation_namespace
                && existing.eligibility_time == request.eligibility_time
                && existing.eligibility_envelope == request.eligibility_envelope
                && existing.recipe_digest == recipe_digest
                && existing.expected_participants == request.expected_participants
                && existing.policy_class == request.policy_class
            {
                return Ok(existing.clone());
            }
            return Err(ResourceError::IdempotencyConflict(
                "completion lease acquisition key was reused with a changed recipe or envelope"
                    .to_owned(),
            ));
        }
        if self
            .acquisitions
            .values()
            .any(|existing| existing.operation_key == request.operation_key)
        {
            return Err(ResourceError::IdempotencyConflict(
                "completion lease operation key was reused by another acquisition".to_owned(),
            ));
        }
        let partition = partition.ok_or_else(|| {
            ResourceError::Authority(
                "completion lease authority/namespace has no run-budget partition".to_owned(),
            )
        })?;
        let global_pending = self
            .acquisitions
            .values()
            .filter(|value| is_pending(value.state))
            .count();
        let authority_pending = self
            .acquisitions
            .values()
            .filter(|value| value.holder == request.holder && is_pending(value.state))
            .count();
        let guaranteed_pending = self
            .acquisitions
            .values()
            .filter(|value| {
                value.holder == request.holder
                    && value.policy_class == CompletionPolicyClassV1::Guaranteed
                    && is_pending(value.state)
            })
            .count();
        let shared_pending = self
            .acquisitions
            .values()
            .filter(|value| {
                value.policy_class == CompletionPolicyClassV1::SharedBurst
                    && is_pending(value.state)
            })
            .count();
        if global_pending >= MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
            || global_pending >= configured_pending
            || authority_pending >= MAX_PENDING_LEASE_ACQUISITIONS_PER_AUTHORITY
            || (request.policy_class == CompletionPolicyClassV1::Guaranteed
                && guaranteed_pending >= usize::from(partition.reserved_pending_slots))
            || (request.policy_class == CompletionPolicyClassV1::SharedBurst
                && shared_pending >= usize::from(budget.shared_pending_slots))
        {
            return Err(ResourceError::LimitExceeded(
                "completion lease pending-admission capacity is exhausted".to_owned(),
            ));
        }
        let units = request.recipe.units_for(&request.eligibility_envelope)?;
        if request.policy_class == CompletionPolicyClassV1::Guaranteed
            && units > partition.guaranteed_units
        {
            return Err(ResourceError::LimitExceeded(
                "completion lease exceeds the authority guarantee".to_owned(),
            ));
        }
        if request.policy_class == CompletionPolicyClassV1::SharedBurst
            && units > partition.maximum_burst_units
        {
            return Err(ResourceError::LimitExceeded(
                "completion lease exceeds the authority burst maximum".to_owned(),
            ));
        }
        let epoch_key = (request.holder.clone(), request.operation_namespace.clone());
        let minute = request.eligibility_time.as_minutes();
        let epoch = self.epochs.entry(epoch_key).or_insert(AdmissionEpochV1 {
            at: request.eligibility_time,
            token_balance: partition.request_token_capacity,
            last_refill_minute: minute,
            next_eligible_minute: minute,
            root_acquisition_count: 0,
        });
        if request.eligibility_time < epoch.at {
            return Err(ResourceError::VersionConflict(
                "completion admission epoch cannot move backward in simulation time".to_owned(),
            ));
        }
        if request.eligibility_time > epoch.at {
            let elapsed = minute.saturating_sub(epoch.last_refill_minute);
            let refill = elapsed
                / i64::try_from(partition.request_token_refill_minutes)
                    .map_err(|_| ResourceError::Overflow)?;
            if refill > 0 {
                let refill = u16::try_from(refill).unwrap_or(u16::MAX);
                epoch.token_balance = epoch
                    .token_balance
                    .saturating_add(refill)
                    .min(partition.request_token_capacity);
                epoch.last_refill_minute = minute;
            }
            epoch.at = request.eligibility_time;
            epoch.root_acquisition_count = 0;
        }
        if minute < epoch.next_eligible_minute
            || epoch.token_balance == 0
            || epoch.root_acquisition_count >= partition.root_acquisition_cap_per_sim_time
        {
            return Err(ResourceError::LimitExceeded(
                "completion lease request token, cooldown, or same-time root cap is exhausted"
                    .to_owned(),
            ));
        }
        epoch.token_balance -= 1;
        epoch.root_acquisition_count += 1;
        epoch.next_eligible_minute = minute
            .checked_add(
                i64::try_from(partition.reacquire_cooldown_minutes)
                    .map_err(|_| ResourceError::Overflow)?,
            )
            .ok_or(ResourceError::Overflow)?;
        let admitted_sequence = self.next_sequence()?;
        let acquisition = CompletionLeaseAcquisitionV1 {
            id: request.id.clone(),
            revision: ResourceRevision::INITIAL,
            operation_key: request.operation_key,
            holder: request.holder,
            operation_namespace: request.operation_namespace,
            eligibility_time: request.eligibility_time,
            eligibility_envelope: request.eligibility_envelope,
            recipe: request.recipe,
            recipe_digest,
            expected_participants: request.expected_participants,
            grants: BTreeMap::new(),
            policy_class: request.policy_class,
            admitted_sequence,
            fairness_round: 0,
            state: CompletionLeaseAcquisitionStateV1::Requested,
            blocker: None,
            refunded_units: 0,
        };
        self.acquisitions
            .insert(acquisition.id.clone(), acquisition.clone());
        Ok(acquisition)
    }

    pub fn grant_capacity(
        &mut self,
        budget: &RunBudgetRevisionV1,
        mut request: GrantCompletionCapacityV1,
    ) -> Result<CompletionCapacityGrantV1, ResourceError> {
        budget.validate()?;
        request.target_versions.sort();
        request.target_versions.dedup();
        if request.target_versions.is_empty() {
            return Err(ResourceError::InvalidDefinition(
                "completion grant must lock at least one exact target".to_owned(),
            ));
        }
        let acquisition = self
            .acquisitions
            .get(&request.acquisition)
            .cloned()
            .ok_or_else(|| {
                ResourceError::NotFound("completion acquisition is unavailable".to_owned())
            })?;
        if acquisition.grants.is_empty()
            && deterministic_completion_fairness_order(self.acquisitions.values().cloned()).first()
                != Some(&request.acquisition)
        {
            return Err(ResourceError::InvalidLifecycle(
                "completion grant violates deterministic admission fairness order".to_owned(),
            ));
        }
        if acquisition.revision != request.expected_acquisition_revision
            || !acquisition
                .expected_participants
                .contains(&request.owner_plugin)
            || !matches!(
                acquisition.state,
                CompletionLeaseAcquisitionStateV1::Requested
                    | CompletionLeaseAcquisitionStateV1::PartiallyGranted
            )
        {
            return Err(ResourceError::VersionConflict(
                "completion acquisition is stale or not grantable".to_owned(),
            ));
        }
        let recipe_digest = acquisition.recipe.digest()?;
        let units = acquisition
            .recipe
            .units_for(&acquisition.eligibility_envelope)?;
        if let Some(existing) = self.grants.get(&request.grant_id) {
            if existing.acquisition == request.acquisition
                && existing.owner_plugin == request.owner_plugin
                && existing.target_versions == request.target_versions
                && existing.recipe_digest == recipe_digest
            {
                return Ok(existing.clone());
            }
            return Err(ResourceError::IdempotencyConflict(
                "completion grant identity was reused with changed targets or recipe".to_owned(),
            ));
        }
        if acquisition.grants.contains_key(&request.owner_plugin)
            || self
                .reserved_units
                .checked_add(units)
                .is_none_or(|value| value > budget.total_completion_units)
        {
            return Err(ResourceError::LimitExceeded(
                "completion capacity is unavailable".to_owned(),
            ));
        }
        let grant = CompletionCapacityGrantV1 {
            id: request.grant_id.clone(),
            revision: ResourceRevision::INITIAL,
            acquisition: acquisition.id.clone(),
            operation_key: acquisition.operation_key,
            owner_plugin: request.owner_plugin.clone(),
            run_budget_revision: budget.revision,
            target_versions: request.target_versions,
            recipe_digest,
            reserved_units: units,
            expires_after_boundary: request
                .current_boundary
                .checked_add(PREACTIVATION_LEASE_TTL_BOUNDARIES)
                .ok_or(ResourceError::Overflow)?,
            activation_deadline_boundary: None,
            state: CompletionGrantStateV1::Held,
            rejection: None,
        };
        self.reserved_units = self
            .reserved_units
            .checked_add(units)
            .ok_or(ResourceError::Overflow)?;
        self.grants.insert(grant.id.clone(), grant.clone());
        self.expiry_due
            .entry(grant.expires_after_boundary)
            .or_default()
            .insert(grant.id.clone());
        let acquisition = self
            .acquisitions
            .get_mut(&request.acquisition)
            .ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "completion acquisition disappeared while granting capacity".to_owned(),
                )
            })?;
        acquisition
            .grants
            .insert(request.owner_plugin, grant.id.clone());
        acquisition.state = if acquisition.grants.len() == acquisition.expected_participants.len() {
            CompletionLeaseAcquisitionStateV1::FullyGranted
        } else {
            CompletionLeaseAcquisitionStateV1::PartiallyGranted
        };
        acquisition.revision = acquisition.revision.next()?;
        Ok(grant)
    }

    pub fn prepare_capacity(
        &mut self,
        request: PrepareCompletionCapacityV1,
    ) -> Result<CompletionCapacityGrantV1, ResourceError> {
        let PrepareCompletionCapacityV1 {
            acquisition: acquisition_id,
            expected_acquisition_revision,
            grant: grant_id,
            expected_grant_revision,
            current_boundary,
            eligibility_envelope_digest,
        } = request;
        let acquisition = self
            .acquisitions
            .get(&acquisition_id)
            .cloned()
            .ok_or_else(|| {
                ResourceError::NotFound("completion acquisition is unavailable".to_owned())
            })?;
        if acquisition.revision != expected_acquisition_revision
            || !matches!(
                acquisition.state,
                CompletionLeaseAcquisitionStateV1::FullyGranted
                    | CompletionLeaseAcquisitionStateV1::Preparing
            )
        {
            return Err(ResourceError::VersionConflict(
                "completion prepare acquisition is stale".to_owned(),
            ));
        }
        if acquisition.eligibility_envelope.digest != eligibility_envelope_digest {
            return self.reject_preparation(
                &acquisition_id,
                &grant_id,
                expected_grant_revision,
                "eligibility_envelope_mismatch",
            );
        }
        let grant_snapshot =
            self.grants.get(&grant_id).cloned().ok_or_else(|| {
                ResourceError::NotFound("completion grant is unavailable".to_owned())
            })?;
        if grant_snapshot.revision != expected_grant_revision
            || grant_snapshot.acquisition != acquisition_id
            || grant_snapshot.state != CompletionGrantStateV1::Held
        {
            return Err(ResourceError::VersionConflict(
                "completion prepare grant is stale or not held".to_owned(),
            ));
        }
        if grant_snapshot.target_versions.iter().any(|target| {
            self.target_locks
                .get(target)
                .is_some_and(|owner| owner != &grant_id)
        }) {
            return self.reject_preparation(
                &acquisition_id,
                &grant_id,
                expected_grant_revision,
                "lease_prepared_conflict",
            );
        }
        if grant_snapshot.expires_after_boundary
            < current_boundary
                .checked_add(ACTIVATION_GUARD_BOUNDARIES)
                .ok_or(ResourceError::Overflow)?
        {
            return self.reject_preparation(
                &acquisition_id,
                &grant_id,
                expected_grant_revision,
                "activation_guard_insufficient",
            );
        }
        let grant = self
            .grants
            .get_mut(&grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if grant.revision != expected_grant_revision
            || grant.acquisition != acquisition_id
            || grant.state != CompletionGrantStateV1::Held
        {
            return Err(ResourceError::VersionConflict(
                "completion prepare grant is stale or not held".to_owned(),
            ));
        }
        grant.state = CompletionGrantStateV1::Prepared;
        grant.activation_deadline_boundary = Some(grant.expires_after_boundary);
        grant.revision = grant.revision.next()?;
        let result = grant.clone();
        for target in &result.target_versions {
            self.target_locks.insert(target.clone(), result.id.clone());
        }
        let acquisition = self.acquisitions.get_mut(&acquisition_id).ok_or_else(|| {
            ResourceError::InvalidDefinition(
                "completion acquisition disappeared while preparing capacity".to_owned(),
            )
        })?;
        acquisition.state = CompletionLeaseAcquisitionStateV1::Preparing;
        if acquisition.grants.values().all(|id| {
            self.grants
                .get(id)
                .is_some_and(|grant| grant.state == CompletionGrantStateV1::Prepared)
        }) {
            acquisition.state = CompletionLeaseAcquisitionStateV1::PreparedAll;
        }
        acquisition.revision = acquisition.revision.next()?;
        Ok(result)
    }

    fn reject_preparation(
        &mut self,
        acquisition_id: &CompletionLeaseAcquisitionId,
        grant_id: &CompletionCapacityGrantId,
        expected_grant_revision: ResourceRevision,
        reason: &str,
    ) -> Result<CompletionCapacityGrantV1, ResourceError> {
        let grant = self
            .grants
            .get_mut(grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if grant.revision != expected_grant_revision
            || grant.acquisition != *acquisition_id
            || grant.state != CompletionGrantStateV1::Held
        {
            return Err(ResourceError::VersionConflict(
                "completion prepare rejection names a stale grant".to_owned(),
            ));
        }
        grant.state = CompletionGrantStateV1::Rejected;
        grant.rejection = Some(reason.to_owned());
        grant.revision = grant.revision.next()?;
        self.reserved_units = self
            .reserved_units
            .checked_sub(grant.reserved_units)
            .ok_or_else(|| {
                ResourceError::Conservation(
                    "completion rejected grant reserved units underflowed".to_owned(),
                )
            })?;
        let result = grant.clone();
        for grants in self.expiry_due.values_mut() {
            grants.remove(grant_id);
        }
        self.expiry_due.retain(|_, grants| !grants.is_empty());
        let acquisition = self.acquisitions.get_mut(acquisition_id).ok_or_else(|| {
            ResourceError::InvalidDefinition(
                "completion acquisition disappeared while rejecting prepare".to_owned(),
            )
        })?;
        acquisition.state = CompletionLeaseAcquisitionStateV1::Aborting;
        acquisition.blocker = Some(reason.to_owned());
        acquisition.refunded_units = acquisition
            .refunded_units
            .checked_add(result.reserved_units)
            .ok_or(ResourceError::Overflow)?;
        acquisition.revision = acquisition.revision.next()?;
        Ok(result)
    }

    pub fn cleanup_aborting(
        &mut self,
        candidate_limit: usize,
    ) -> Result<Vec<CompletionLeaseAcquisitionId>, ResourceError> {
        if candidate_limit == 0 || candidate_limit > MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL {
            return Err(ResourceError::LimitExceeded(
                "completion cleanup candidate limit is invalid".to_owned(),
            ));
        }
        let candidates = self
            .acquisitions
            .values()
            .filter(|value| value.state == CompletionLeaseAcquisitionStateV1::Aborting)
            .map(|value| value.id.clone())
            .take(candidate_limit.saturating_add(1))
            .collect::<Vec<_>>();
        if candidates.len() > candidate_limit {
            return Err(ResourceError::LimitExceeded(
                "completion cleanup due-work budget was exceeded".to_owned(),
            ));
        }
        for acquisition_id in &candidates {
            let grant_ids = self.acquisitions[acquisition_id]
                .grants
                .values()
                .cloned()
                .collect::<Vec<_>>();
            for grant_id in grant_ids {
                self.release_grant(&grant_id)?;
            }
            let acquisition = self.acquisitions.get_mut(acquisition_id).ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "completion acquisition disappeared during autonomous cleanup".to_owned(),
                )
            })?;
            acquisition.state = CompletionLeaseAcquisitionStateV1::Released;
            acquisition.revision = acquisition.revision.next()?;
        }
        Ok(candidates)
    }

    pub(crate) fn reject_prepare_exact_mismatch(
        &mut self,
        request: &PrepareCompletionCapacityV1,
    ) -> Result<CompletionCapacityGrantV1, ResourceError> {
        self.reject_preparation(
            &request.acquisition,
            &request.grant,
            request.expected_grant_revision,
            "prepare_exact_target_or_envelope_mismatch",
        )
    }

    pub fn status_for(
        &self,
        holder: &KnowledgeHolderRef,
        acquisition_id: &CompletionLeaseAcquisitionId,
    ) -> Result<CompletionLeaseStatusDtoV1, ResourceError> {
        let acquisition = self.acquisitions.get(acquisition_id).ok_or_else(|| {
            ResourceError::NotFound("completion lease acquisition is unavailable".to_owned())
        })?;
        if &acquisition.holder != holder {
            return Err(ResourceError::Authority(
                "completion lease status is holder-bound".to_owned(),
            ));
        }
        let mut grant_states = BTreeMap::new();
        let mut exact_grant_versions = BTreeMap::new();
        let mut expiry_boundaries = BTreeMap::new();
        let mut activation_deadlines = BTreeMap::new();
        for (participant, id) in &acquisition.grants {
            let grant = self.grants.get(id).ok_or_else(|| {
                ResourceError::InvalidDefinition("acquisition lost a participant grant".to_owned())
            })?;
            grant_states.insert(participant.clone(), grant.state);
            exact_grant_versions.insert(participant.clone(), grant.revision);
            expiry_boundaries.insert(participant.clone(), grant.expires_after_boundary);
            if let Some(deadline) = grant.activation_deadline_boundary {
                activation_deadlines.insert(participant.clone(), deadline);
            }
        }
        Ok(CompletionLeaseStatusDtoV1 {
            acquisition: acquisition.id.clone(),
            operation_key: acquisition.operation_key.clone(),
            state: acquisition.state,
            grant_states,
            exact_grant_versions,
            eligibility_time: acquisition.eligibility_time,
            expiry_boundaries,
            activation_deadlines,
            blocker: acquisition.blocker.clone(),
            refunded_units: acquisition.refunded_units,
            next_eligible_action: next_action(acquisition.state).to_owned(),
        })
    }

    pub fn abort(
        &mut self,
        holder: &KnowledgeHolderRef,
        acquisition_id: &CompletionLeaseAcquisitionId,
        expected_revision: ResourceRevision,
    ) -> Result<&'static str, ResourceError> {
        let acquisition = self.acquisitions.get_mut(acquisition_id).ok_or_else(|| {
            ResourceError::NotFound("completion lease acquisition is unavailable".to_owned())
        })?;
        if &acquisition.holder != holder {
            return Err(ResourceError::Authority(
                "only the initiating holder may abort a resource lease".to_owned(),
            ));
        }
        if acquisition.state == CompletionLeaseAcquisitionStateV1::Activated {
            return Ok("already_activated");
        }
        if matches!(
            acquisition.state,
            CompletionLeaseAcquisitionStateV1::Released
                | CompletionLeaseAcquisitionStateV1::Expired
        ) {
            return Ok("already_released");
        }
        if acquisition.revision != expected_revision {
            return Err(ResourceError::VersionConflict(
                "completion lease acquisition revision is stale".to_owned(),
            ));
        }
        acquisition.state = CompletionLeaseAcquisitionStateV1::Aborting;
        acquisition.revision = acquisition.revision.next()?;
        let grant_ids: Vec<_> = acquisition.grants.values().cloned().collect();
        let _ = acquisition;
        for grant_id in grant_ids {
            self.release_grant(&grant_id)?;
        }
        let acquisition = self.acquisitions.get_mut(acquisition_id).ok_or_else(|| {
            ResourceError::InvalidDefinition(
                "completion acquisition disappeared while releasing capacity".to_owned(),
            )
        })?;
        acquisition.state = CompletionLeaseAcquisitionStateV1::Released;
        acquisition.revision = acquisition.revision.next()?;
        Ok("released")
    }

    pub fn activate_single_owner(
        &mut self,
        acquisition_id: &CompletionLeaseAcquisitionId,
        grant_id: &CompletionCapacityGrantId,
        boundary: u64,
    ) -> Result<CompletionLeaseActivationCertificateV1, ResourceError> {
        let acquisition = self.acquisitions.get(acquisition_id).ok_or_else(|| {
            ResourceError::NotFound("completion lease acquisition is unavailable".to_owned())
        })?;
        let grant = self.grants.get(grant_id).ok_or_else(|| {
            ResourceError::NotFound("completion capacity grant is unavailable".to_owned())
        })?;
        self.activate_capacity(ActivateCompletionLeaseV1 {
            acquisition: acquisition_id.clone(),
            expected_acquisition_revision: acquisition.revision,
            grant: grant_id.clone(),
            expected_grant_revision: grant.revision,
            at: acquisition.eligibility_time,
            current_boundary: boundary,
            eligibility_envelope_digest: acquisition.eligibility_envelope.digest.clone(),
        })
    }

    pub fn activate_capacity(
        &mut self,
        request: ActivateCompletionLeaseV1,
    ) -> Result<CompletionLeaseActivationCertificateV1, ResourceError> {
        let acquisition_snapshot = self
            .acquisitions
            .get(&request.acquisition)
            .cloned()
            .ok_or_else(|| {
                ResourceError::NotFound("completion lease acquisition is unavailable".to_owned())
            })?;
        let grant = self.grants.get(&request.grant).cloned().ok_or_else(|| {
            ResourceError::NotFound("completion capacity grant is unavailable".to_owned())
        })?;
        if acquisition_snapshot.revision != request.expected_acquisition_revision
            || acquisition_snapshot.state != CompletionLeaseAcquisitionStateV1::PreparedAll
            || acquisition_snapshot.eligibility_time != request.at
            || acquisition_snapshot.eligibility_envelope.digest
                != request.eligibility_envelope_digest
            || grant.revision != request.expected_grant_revision
            || grant.acquisition != request.acquisition
            || grant.state != CompletionGrantStateV1::Prepared
        {
            return Err(ResourceError::VersionConflict(
                "completion activation exact acquisition, grant, time, or envelope differs"
                    .to_owned(),
            ));
        }
        let mut prepared_grants = Vec::new();
        let mut locked_target_versions = Vec::new();
        let mut earliest_deadline = u64::MAX;
        for grant_id in acquisition_snapshot.grants.values() {
            let prepared = self.grants.get(grant_id).ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "completion activation lost a participant grant".to_owned(),
                )
            })?;
            if prepared.state != CompletionGrantStateV1::Prepared {
                return Err(ResourceError::InvalidLifecycle(
                    "completion activation requires every participant prepared".to_owned(),
                ));
            }
            let deadline = prepared.activation_deadline_boundary.ok_or_else(|| {
                ResourceError::InvalidLifecycle(
                    "prepared completion grant has no activation deadline".to_owned(),
                )
            })?;
            earliest_deadline = earliest_deadline.min(deadline);
            prepared_grants.push((prepared.id.clone(), prepared.revision));
            locked_target_versions.extend(prepared.target_versions.iter().cloned());
        }
        if request.current_boundary >= earliest_deadline {
            return Err(ResourceError::InvalidLifecycle(
                "activation must occur strictly before every prepared deadline".to_owned(),
            ));
        }
        prepared_grants.sort();
        locked_target_versions.sort();
        locked_target_versions.dedup();
        let acquisition = self
            .acquisitions
            .get_mut(&request.acquisition)
            .ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "completion acquisition disappeared while activating".to_owned(),
                )
            })?;
        acquisition.state = CompletionLeaseAcquisitionStateV1::Activated;
        acquisition.revision = acquisition.revision.next()?;
        let mut certificate = CompletionLeaseActivationCertificateV1 {
            acquisition: acquisition.id.clone(),
            acquisition_revision: acquisition.revision,
            operation_key: acquisition.operation_key.clone(),
            prepared_grants,
            locked_target_versions,
            recipe_digest: acquisition.recipe_digest.clone(),
            eligibility_time: acquisition.eligibility_time,
            eligibility_envelope_digest: acquisition.eligibility_envelope.digest.clone(),
            activation_boundary: request.current_boundary,
            semantic_digest: String::new(),
        };
        certificate.semantic_digest = canonical_digest(
            "canwu.resource.completion-activation-certificate.v1",
            &certificate,
        )?;
        self.certificates
            .insert(certificate.acquisition.clone(), certificate.clone());
        for (grant_id, _) in &certificate.prepared_grants {
            for grants in self.expiry_due.values_mut() {
                grants.remove(grant_id);
            }
        }
        self.expiry_due.retain(|_, grants| !grants.is_empty());
        Ok(certificate)
    }

    pub fn consume_grant(
        &mut self,
        certificate: &CompletionLeaseActivationCertificateV1,
        grant_id: &CompletionCapacityGrantId,
    ) -> Result<(), ResourceError> {
        self.consume_authoritative_grant(
            certificate,
            grant_id,
            certificate.eligibility_time,
            &certificate.locked_target_versions,
        )
    }

    pub fn consume_authoritative_grant(
        &mut self,
        certificate: &CompletionLeaseActivationCertificateV1,
        grant_id: &CompletionCapacityGrantId,
        at: SimTime,
        required_targets: &[CompletionLockedTargetV1],
    ) -> Result<(), ResourceError> {
        let mut detached = certificate.clone();
        let recorded = std::mem::take(&mut detached.semantic_digest);
        if recorded
            != canonical_digest(
                "canwu.resource.completion-activation-certificate.v1",
                &detached,
            )?
        {
            return Err(ResourceError::InvalidDefinition(
                "completion activation certificate digest is invalid".to_owned(),
            ));
        }
        if self.certificates.get(&certificate.acquisition) != Some(certificate)
            || certificate.eligibility_time != at
        {
            return Err(ResourceError::VersionConflict(
                "completion certificate is not the authoritative persisted same-time version"
                    .to_owned(),
            ));
        }
        let acquisition = self
            .acquisitions
            .get(&certificate.acquisition)
            .ok_or_else(|| {
                ResourceError::NotFound("completion acquisition is unavailable".to_owned())
            })?;
        if acquisition.state != CompletionLeaseAcquisitionStateV1::Activated
            || acquisition.revision != certificate.acquisition_revision
            || acquisition.eligibility_envelope.digest != certificate.eligibility_envelope_digest
        {
            return Err(ResourceError::VersionConflict(
                "completion certificate no longer binds the authoritative acquisition".to_owned(),
            ));
        }
        let mut required_targets = required_targets.to_vec();
        required_targets.sort();
        required_targets.dedup();
        let grant = self
            .grants
            .get_mut(grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if certificate.acquisition != grant.acquisition
            || certificate.operation_key != grant.operation_key
            || !certificate
                .prepared_grants
                .contains(&(grant.id.clone(), grant.revision))
            || grant.state != CompletionGrantStateV1::Prepared
            || grant.target_versions != required_targets
            || grant
                .target_versions
                .iter()
                .any(|target| self.target_locks.get(target) != Some(grant_id))
        {
            return Err(ResourceError::VersionConflict(
                "completion certificate does not bind the exact prepared grant".to_owned(),
            ));
        }
        grant.state = CompletionGrantStateV1::Consumed;
        grant.revision = grant.revision.next()?;
        Ok(())
    }

    pub fn complete_grant(
        &mut self,
        acquisition_id: &CompletionLeaseAcquisitionId,
        grant_id: &CompletionCapacityGrantId,
    ) -> Result<(), ResourceError> {
        let grant = self
            .grants
            .get(grant_id)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if grant.acquisition != *acquisition_id
            || !matches!(
                grant.state,
                CompletionGrantStateV1::Consumed | CompletionGrantStateV1::Completed
            )
        {
            return Err(ResourceError::InvalidLifecycle(
                "completion release requires the exact consumed grant".to_owned(),
            ));
        }
        let participant_ids = self
            .acquisitions
            .get(acquisition_id)
            .ok_or_else(|| {
                ResourceError::InvalidDefinition("completion grant is orphaned".to_owned())
            })?
            .grants
            .values()
            .cloned()
            .collect::<Vec<_>>();
        if participant_ids.iter().any(|id| {
            self.grants.get(id).is_none_or(|participant| {
                !matches!(
                    participant.state,
                    CompletionGrantStateV1::Consumed | CompletionGrantStateV1::Completed
                )
            })
        }) {
            return Err(ResourceError::InvalidLifecycle(
                "completion cannot finish until every participant grant is consumed".to_owned(),
            ));
        }
        for participant_id in participant_ids {
            let participant = self
                .grants
                .get_mut(&participant_id)
                .expect("participant grant was checked");
            if participant.state == CompletionGrantStateV1::Completed {
                continue;
            }
            participant.state = CompletionGrantStateV1::Completed;
            participant.revision = participant.revision.next()?;
            self.reserved_units = self
                .reserved_units
                .checked_sub(participant.reserved_units)
                .ok_or_else(|| {
                    ResourceError::Conservation("completion reserved units underflowed".to_owned())
                })?;
            remove_owned_target_locks(
                &mut self.target_locks,
                &participant.id,
                &participant.target_versions,
            );
        }
        let acquisition = self.acquisitions.get_mut(acquisition_id).ok_or_else(|| {
            ResourceError::InvalidDefinition("completion grant is orphaned".to_owned())
        })?;
        acquisition.state = CompletionLeaseAcquisitionStateV1::Released;
        acquisition.revision = acquisition.revision.next()?;
        Ok(())
    }

    pub fn release_capacity(
        &mut self,
        request: &ReleaseCompletionCapacityV1,
    ) -> Result<(), ResourceError> {
        let acquisition = self.acquisitions.get(&request.acquisition).ok_or_else(|| {
            ResourceError::NotFound("completion acquisition is unavailable".to_owned())
        })?;
        let grant = self
            .grants
            .get(&request.grant)
            .ok_or_else(|| ResourceError::NotFound("completion grant is unavailable".to_owned()))?;
        if acquisition.revision != request.expected_acquisition_revision
            || grant.revision != request.expected_grant_revision
            || grant.acquisition != request.acquisition
        {
            return Err(ResourceError::VersionConflict(
                "completion release exact acquisition or grant differs".to_owned(),
            ));
        }
        self.release_grant(&request.grant)?;
        let acquisition = self
            .acquisitions
            .get_mut(&request.acquisition)
            .ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "completion acquisition disappeared while releasing".to_owned(),
                )
            })?;
        if acquisition.grants.values().all(|grant_id| {
            self.grants.get(grant_id).is_some_and(|grant| {
                matches!(
                    grant.state,
                    CompletionGrantStateV1::Released
                        | CompletionGrantStateV1::Expired
                        | CompletionGrantStateV1::Completed
                        | CompletionGrantStateV1::Rejected
                )
            })
        }) {
            acquisition.state = CompletionLeaseAcquisitionStateV1::Released;
            acquisition.revision = acquisition.revision.next()?;
        }
        Ok(())
    }

    /// Expires every held or prepared grant that falls due at or before
    /// `request.current_boundary`, and with each one its whole lease.
    ///
    /// A lease expires whole: every other grant it still holds or has
    /// prepared expires at the same time, gives its reserved units back
    /// (counted in the acquisition's `refunded_units`), and frees only the
    /// target locks it took itself. The result names every grant that
    /// expired: first the grants that fell due, in due order (boundary, then
    /// grant id), then the other grants of their leases, lease by lease in
    /// acquisition id order and, within a lease, in participant order.
    pub fn expire_capacity(
        &mut self,
        request: &ExpireCompletionCapacityV1,
    ) -> Result<Vec<CompletionCapacityGrantId>, ResourceError> {
        if request.candidate_limit == 0
            || request.candidate_limit > MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
        {
            return Err(ResourceError::LimitExceeded(
                "completion expiry candidate limit is invalid".to_owned(),
            ));
        }
        let candidates: Vec<_> = self
            .expiry_due
            .range(..=request.current_boundary)
            .flat_map(|(_, grants)| grants.iter().cloned())
            .take(request.candidate_limit.saturating_add(1))
            .collect();
        if candidates.len() > request.candidate_limit {
            return Err(ResourceError::LimitExceeded(
                "completion expiry due-work budget was exceeded".to_owned(),
            ));
        }
        let mut expired = Vec::new();
        for grant_id in candidates {
            let Some(grant) = self.grants.get(&grant_id).cloned() else {
                return Err(ResourceError::InvalidDefinition(
                    "completion expiry index contains an unavailable grant".to_owned(),
                ));
            };
            if !matches!(
                grant.state,
                CompletionGrantStateV1::Held | CompletionGrantStateV1::Prepared
            ) {
                continue;
            }
            let acquisition = self.acquisitions.get(&grant.acquisition).ok_or_else(|| {
                ResourceError::InvalidDefinition("completion expiry grant is orphaned".to_owned())
            })?;
            if request.at < acquisition.eligibility_time {
                return Err(ResourceError::VersionConflict(
                    "completion expiry cannot move before eligibility time".to_owned(),
                ));
            }
            self.release_grant(&grant_id)?;
            let grant = self.grants.get_mut(&grant_id).ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "completion grant disappeared during expiry".to_owned(),
                )
            })?;
            grant.state = CompletionGrantStateV1::Expired;
            let acquisition = self
                .acquisitions
                .get_mut(&grant.acquisition)
                .ok_or_else(|| {
                    ResourceError::InvalidDefinition(
                        "completion acquisition disappeared during expiry".to_owned(),
                    )
                })?;
            acquisition.state = CompletionLeaseAcquisitionStateV1::Expired;
            acquisition.blocker = Some("preactivation_expired".to_owned());
            acquisition.revision = acquisition.revision.next()?;
            expired.push(grant_id);
        }
        // A lease expires whole. Every other grant it still holds or has
        // prepared expires with it and gives its reserved units back, since
        // an expired lease leaves the root with all its grants (E-70). The
        // grants that fell due came first, in due order; the rest follow
        // lease by lease, in participant order.
        let expired_leases: BTreeSet<_> = expired
            .iter()
            .filter_map(|grant_id| self.grants.get(grant_id))
            .map(|grant| grant.acquisition.clone())
            .collect();
        for acquisition_id in expired_leases {
            let siblings: Vec<_> = self
                .acquisitions
                .get(&acquisition_id)
                .ok_or_else(|| {
                    ResourceError::InvalidDefinition(
                        "completion acquisition disappeared during expiry".to_owned(),
                    )
                })?
                .grants
                .values()
                .cloned()
                .collect();
            for grant_id in siblings {
                let Some(grant) = self.grants.get(&grant_id) else {
                    return Err(ResourceError::InvalidDefinition(
                        "completion acquisition names an unavailable grant".to_owned(),
                    ));
                };
                if !matches!(
                    grant.state,
                    CompletionGrantStateV1::Held | CompletionGrantStateV1::Prepared
                ) {
                    continue;
                }
                self.release_grant(&grant_id)?;
                let grant = self.grants.get_mut(&grant_id).ok_or_else(|| {
                    ResourceError::InvalidDefinition(
                        "completion grant disappeared during expiry".to_owned(),
                    )
                })?;
                grant.state = CompletionGrantStateV1::Expired;
                let acquisition = self.acquisitions.get_mut(&acquisition_id).ok_or_else(|| {
                    ResourceError::InvalidDefinition(
                        "completion acquisition disappeared during expiry".to_owned(),
                    )
                })?;
                acquisition.revision = acquisition.revision.next()?;
                expired.push(grant_id);
            }
        }
        for grants in self.expiry_due.values_mut() {
            grants.retain(|grant_id| {
                self.grants.get(grant_id).is_some_and(|grant| {
                    matches!(
                        grant.state,
                        CompletionGrantStateV1::Held | CompletionGrantStateV1::Prepared
                    )
                })
            });
        }
        self.expiry_due.retain(|_, grants| !grants.is_empty());
        Ok(expired)
    }

    #[must_use]
    pub fn certificate(
        &self,
        acquisition: &CompletionLeaseAcquisitionId,
    ) -> Option<&CompletionLeaseActivationCertificateV1> {
        self.certificates.get(acquisition)
    }

    pub fn record_receipt(
        &mut self,
        operation_key: ResourceOperationKey,
        acquisition: CompletionLeaseAcquisitionId,
        grant: Option<CompletionCapacityGrantId>,
        action: CompletionLeaseReceiptActionV1,
        reason: Option<String>,
    ) -> Result<CompletionLeaseReceiptV1, ResourceError> {
        let state = self
            .acquisitions
            .get(&acquisition)
            .map_or(CompletionLeaseAcquisitionStateV1::Released, |value| {
                value.state
            });
        let refunded_units = self
            .acquisitions
            .get(&acquisition)
            .map_or(0, |value| value.refunded_units);
        let reserved_units = grant
            .as_ref()
            .and_then(|id| self.grants.get(id))
            .map_or(0, |value| value.reserved_units);
        let sequence = self.next_sequence()?;
        let mut receipt = CompletionLeaseReceiptV1 {
            sequence,
            operation_key,
            acquisition,
            grant,
            action,
            state,
            reserved_units,
            refunded_units,
            reason,
            semantic_digest: String::new(),
        };
        receipt.semantic_digest =
            canonical_digest("canwu.resource.completion-lease-receipt.v1", &receipt)?;
        self.receipts.insert(sequence, receipt.clone());
        Ok(receipt)
    }

    fn release_grant(&mut self, grant_id: &CompletionCapacityGrantId) -> Result<(), ResourceError> {
        let (state, acquisition_id, reserved_units, targets) = {
            let grant = self.grants.get_mut(grant_id).ok_or_else(|| {
                ResourceError::NotFound("completion capacity grant is unavailable".to_owned())
            })?;
            if matches!(
                grant.state,
                CompletionGrantStateV1::Released
                    | CompletionGrantStateV1::Expired
                    | CompletionGrantStateV1::Completed
            ) {
                return Ok(());
            }
            if grant.state == CompletionGrantStateV1::Consumed {
                return Err(ResourceError::InvalidLifecycle(
                    "an activated consumed grant cannot be released".to_owned(),
                ));
            }
            let state = grant.state;
            grant.state = CompletionGrantStateV1::Released;
            grant.revision = grant.revision.next()?;
            (
                state,
                grant.acquisition.clone(),
                grant.reserved_units,
                grant.target_versions.clone(),
            )
        };
        if state != CompletionGrantStateV1::Rejected {
            self.reserved_units =
                self.reserved_units
                    .checked_sub(reserved_units)
                    .ok_or_else(|| {
                        ResourceError::Conservation(
                            "completion reserved units underflowed".to_owned(),
                        )
                    })?;
            // A held grant never took locks, so it frees none (E-69).
            if state == CompletionGrantStateV1::Prepared {
                remove_owned_target_locks(&mut self.target_locks, grant_id, &targets);
            }
            let acquisition = self
                .acquisitions
                .get_mut(&acquisition_id)
                .ok_or_else(|| ResourceError::InvalidDefinition("grant is orphaned".to_owned()))?;
            acquisition.refunded_units = acquisition
                .refunded_units
                .checked_add(reserved_units)
                .ok_or(ResourceError::Overflow)?;
        }
        for grants in self.expiry_due.values_mut() {
            grants.remove(grant_id);
        }
        self.expiry_due.retain(|_, grants| !grants.is_empty());
        Ok(())
    }

    fn next_sequence(&mut self) -> Result<u64, ResourceError> {
        let current = self.next_sequence;
        self.next_sequence = current.checked_add(1).ok_or(ResourceError::Overflow)?;
        Ok(current)
    }

    pub fn validate(&self, budget: &RunBudgetRevisionV1) -> Result<(), ResourceError> {
        budget.validate()?;
        let mut computed_reserved = 0_u64;
        for (id, grant) in &self.grants {
            // A grant admitted under an earlier budget revision stays valid.
            if id != &grant.id
                || !self.acquisitions.contains_key(&grant.acquisition)
                || grant.run_budget_revision > budget.revision
            {
                return Err(ResourceError::InvalidDefinition(
                    "completion grant identity, acquisition, or budget revision is invalid"
                        .to_owned(),
                ));
            }
            if matches!(
                grant.state,
                CompletionGrantStateV1::Held
                    | CompletionGrantStateV1::Prepared
                    | CompletionGrantStateV1::Consumed
            ) {
                computed_reserved = computed_reserved
                    .checked_add(grant.reserved_units)
                    .ok_or(ResourceError::Overflow)?;
            }
        }
        if computed_reserved != self.reserved_units
            || computed_reserved > budget.total_completion_units
        {
            return Err(ResourceError::Conservation(
                "completion lease reserved totals do not reconcile".to_owned(),
            ));
        }
        for (id, acquisition) in &self.acquisitions {
            acquisition.eligibility_envelope.validate()?;
            acquisition
                .recipe
                .validate_for(&acquisition.eligibility_envelope)?;
            let batch = &acquisition.eligibility_envelope.operation_batch;
            if id != &acquisition.id
                || (!batch.is_empty()
                    && batch_lease_can_fit(batch) != Ok(acquisition.recipe.receipts))
                || acquisition.recipe_digest != acquisition.recipe.digest()?
                || acquisition.expected_participants.len() > MAX_GRANTS_PER_ACQUISITION
                || acquisition
                    .grants
                    .keys()
                    .any(|participant| !acquisition.expected_participants.contains(participant))
            {
                return Err(ResourceError::InvalidDefinition(
                    "completion acquisition closure is invalid".to_owned(),
                ));
            }
        }
        for (target, grant_id) in &self.target_locks {
            let grant = self.grants.get(grant_id).ok_or_else(|| {
                ResourceError::InvalidDefinition("completion target lock is orphaned".to_owned())
            })?;
            if !grant.target_versions.contains(target)
                || !matches!(
                    grant.state,
                    CompletionGrantStateV1::Prepared | CompletionGrantStateV1::Consumed
                )
            {
                return Err(ResourceError::InvalidDefinition(
                    "completion target lock does not bind a prepared or consumed grant".to_owned(),
                ));
            }
        }
        for grant in self.grants.values().filter(|grant| {
            matches!(
                grant.state,
                CompletionGrantStateV1::Prepared | CompletionGrantStateV1::Consumed
            )
        }) {
            if grant
                .target_versions
                .iter()
                .any(|target| self.target_locks.get(target) != Some(&grant.id))
            {
                return Err(ResourceError::InvalidDefinition(
                    "prepared completion grant is missing an exact target lock".to_owned(),
                ));
            }
        }
        let indexed_due: BTreeSet<_> = self
            .expiry_due
            .values()
            .flat_map(|grants| grants.iter().cloned())
            .collect();
        let expected_due: BTreeSet<_> = self
            .grants
            .values()
            .filter(|grant| {
                matches!(
                    grant.state,
                    CompletionGrantStateV1::Held | CompletionGrantStateV1::Prepared
                ) && self
                    .acquisitions
                    .get(&grant.acquisition)
                    .is_some_and(|acquisition| {
                        acquisition.state != CompletionLeaseAcquisitionStateV1::Activated
                    })
            })
            .map(|grant| grant.id.clone())
            .collect();
        if indexed_due != expected_due {
            return Err(ResourceError::InvalidDefinition(
                "completion expiry due index differs from hot grant state".to_owned(),
            ));
        }
        for (acquisition_id, certificate) in &self.certificates {
            let mut detached = certificate.clone();
            let digest = std::mem::take(&mut detached.semantic_digest);
            if acquisition_id != &certificate.acquisition
                || digest
                    != canonical_digest(
                        "canwu.resource.completion-activation-certificate.v1",
                        &detached,
                    )?
                // The certificate carries the digest of the envelope its
                // acquisition holds, which binds the lease's operation.
                || self.acquisitions.get(acquisition_id).is_none_or(|acquisition| {
                    acquisition.eligibility_envelope.digest
                        != certificate.eligibility_envelope_digest
                })
            {
                return Err(ResourceError::InvalidDefinition(
                    "completion activation certificate is forged or orphaned".to_owned(),
                ));
            }
        }
        for receipt in self.receipts.values() {
            let mut detached = receipt.clone();
            let digest = std::mem::take(&mut detached.semantic_digest);
            if digest != canonical_digest("canwu.resource.completion-lease-receipt.v1", &detached)?
            {
                return Err(ResourceError::InvalidDefinition(
                    "completion lease receipt semantic digest is forged".to_owned(),
                ));
            }
        }
        self.validate_batch_members()
    }

    /// Checks the batch member states against the leases they belong to: a
    /// listed lease is held and binds a batch, lists only its own members,
    /// and lists any only once it is active, its grant consumed or completed.
    fn validate_batch_members(&self) -> Result<(), ResourceError> {
        for (acquisition_id, states) in &self.batch_members {
            let valid = !states.is_empty()
                && self
                    .acquisitions
                    .get(acquisition_id)
                    .is_some_and(|acquisition| {
                        matches!(
                            acquisition.state,
                            CompletionLeaseAcquisitionStateV1::Activated
                                | CompletionLeaseAcquisitionStateV1::Released
                        ) && states
                            .keys()
                            .all(|key| acquisition.eligibility_envelope.batch_member(key).is_some())
                            && acquisition
                                .grants
                                .get(crate::PLUGIN_NAME)
                                .and_then(|grant| self.grants.get(grant))
                                .is_some_and(|grant| {
                                    matches!(
                                        grant.state,
                                        CompletionGrantStateV1::Consumed
                                            | CompletionGrantStateV1::Completed
                                    )
                                })
                    });
            if !valid {
                return Err(ResourceError::InvalidDefinition(
                    "completion batch member states do not belong to a batch lease the book holds"
                        .to_owned(),
                ));
            }
        }
        for (id, acquisition) in &self.acquisitions {
            if acquisition.eligibility_envelope.operation_batch.is_empty() {
                continue;
            }
            self.validate_batch_lease_state(id, acquisition)?;
        }
        Ok(())
    }

    /// Checks one batch lease against its member states and its grant's
    /// locks: an active lease whose grant is consumed has redeemed a member,
    /// one whose grant is not has redeemed none, and a completed one has
    /// closed every member; the grant locks, besides what the lease found,
    /// only later revisions of the accounts and transfers it found, and
    /// those only while a member awaits redemption.
    fn validate_batch_lease_state(
        &self,
        id: &CompletionLeaseAcquisitionId,
        acquisition: &CompletionLeaseAcquisitionV1,
    ) -> Result<(), ResourceError> {
        let invalid = |reason: &str| {
            Err(ResourceError::InvalidDefinition(format!(
                "completion batch lease state is invalid: {reason}"
            )))
        };
        let states = self.batch_members.get(id);
        let Some(grant) = acquisition
            .grants
            .get(crate::PLUGIN_NAME)
            .and_then(|grant| self.grants.get(grant))
        else {
            return if states.is_some() {
                invalid("member states without a resource grant")
            } else {
                Ok(())
            };
        };
        match (acquisition.state, grant.state) {
            (CompletionLeaseAcquisitionStateV1::Activated, CompletionGrantStateV1::Consumed) => {
                if states.is_none() {
                    return invalid("a consumed grant without a redeemed member");
                }
                let Some(certificate) = self.certificates.get(id) else {
                    return invalid("an active lease without its certificate");
                };
                let found = &certificate.locked_target_versions;
                let awaits = self.batch_awaits_redemption(id);
                for target in grant
                    .target_versions
                    .iter()
                    .filter(|held| !found.contains(held))
                {
                    let follows_found = is_followed_kind(target)
                        && found.iter().any(|candidate| {
                            target_record(candidate) == target_record(target)
                                && target_revision(candidate) < target_revision(target)
                        });
                    if !awaits || !follows_found {
                        return invalid(
                            "the grant locks a revision the lease did not find or no longer follows",
                        );
                    }
                }
                // A `Release` gave up the targets only released members name;
                // every other target the lease found stays locked.
                let released_only = self.released_only_targets(acquisition);
                if found.iter().any(|target| {
                    grant.target_versions.contains(target) == released_only.contains(target)
                }) {
                    return invalid(
                        "the grant gave up a target the lease found, or kept one only released members name",
                    );
                }
            }
            (CompletionLeaseAcquisitionStateV1::Released, CompletionGrantStateV1::Completed) => {
                let closed =
                    acquisition
                        .eligibility_envelope
                        .operation_batch
                        .iter()
                        .all(|member| {
                            states
                                .and_then(|states| states.get(&member.operation_key))
                                .is_some_and(|state| {
                                    *state != CompletionBatchMemberStateV1::TransferOpen
                                })
                        });
                if !closed {
                    return invalid("a completed lease with a member still open");
                }
            }
            _ => {
                if states.is_some() {
                    return invalid("member states on a lease that redeemed none");
                }
            }
        }
        Ok(())
    }
}

/// Refuses a batch lease ([`EligibilityEnvelopeV1::operation_batch`]) with
/// another participant than the resource plugin, or whose recipe does not
/// reserve exactly the terminal records its lifecycle writes as reserved
/// work ([`batch_lease_can_fit`]): each member's
/// ([`CompletionBatchMemberV1::terminal_records`]), and a closing
/// `Release`'s ([`COMPLETION_BATCH_LEASE_RECORDS`]).
fn validate_batch_lease(request: &RequestCompletionLeaseV1) -> Result<(), ResourceError> {
    let members = &request.eligibility_envelope.operation_batch;
    if members.is_empty() {
        return Ok(());
    }
    if request.expected_participants.len() != 1
        || !request.expected_participants.contains(crate::PLUGIN_NAME)
    {
        return Err(ResourceError::InvalidDefinition(
            "a batch completion lease has the resource plugin as its only participant".to_owned(),
        ));
    }
    let needed = batch_lease_can_fit(members)
        .map_err(|reason| ResourceError::LimitExceeded(reason.to_string()))?;
    if request.recipe.receipts != needed {
        return Err(ResourceError::LimitExceeded(format!(
            "a batch completion lease reserves exactly the {needed} terminal records its members and its release write, not {}",
            request.recipe.receipts
        )));
    }
    Ok(())
}

/// A held, prepared, or consumed external participant: one that may still
/// take or hold target locks under its grant id.
const fn is_live_external_participant(state: CompletionGrantStateV1) -> bool {
    matches!(
        state,
        CompletionGrantStateV1::Held
            | CompletionGrantStateV1::Prepared
            | CompletionGrantStateV1::Consumed
    )
}

/// Removes each lock on `targets` that `grant` owns and leaves every other
/// lock alone. Callers pass only a grant that prepared or consumed: one that
/// never prepared took no lock, and a target it names may be locked by
/// another grant that prepared it, so ending the first must not free the
/// second one's target (E-69).
fn remove_owned_target_locks(
    target_locks: &mut BTreeMap<CompletionLockedTargetV1, CompletionCapacityGrantId>,
    grant: &CompletionCapacityGrantId,
    targets: &[CompletionLockedTargetV1],
) {
    for target in targets {
        if target_locks.get(target) == Some(grant) {
            target_locks.remove(target);
        }
    }
}

// JSON object keys cannot represent either the holder/namespace tuple or the
// typed target enum. Persist these maps as sorted entry arrays while retaining
// BTreeMap lookup semantics in memory. The explicit duplicate check also keeps
// restore validation from silently accepting a forged last-write-wins entry.
mod completion_epoch_map {
    use super::*;

    pub fn serialize<S>(
        value: &BTreeMap<(KnowledgeHolderRef, String), AdmissionEpochV1>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        value.iter().collect::<Vec<_>>().serialize(serializer)
    }

    pub fn deserialize<'de, D>(
        deserializer: D,
    ) -> Result<BTreeMap<(KnowledgeHolderRef, String), AdmissionEpochV1>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let entries =
            Vec::<((KnowledgeHolderRef, String), AdmissionEpochV1)>::deserialize(deserializer)?;
        let mut result = BTreeMap::new();
        for (key, value) in entries {
            if result.insert(key, value).is_some() {
                return Err(<D::Error as serde::de::Error>::custom(
                    "duplicate completion admission epoch",
                ));
            }
        }
        Ok(result)
    }
}

mod completion_target_lock_map {
    use super::*;

    pub fn serialize<S>(
        value: &BTreeMap<CompletionLockedTargetV1, CompletionCapacityGrantId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        value.iter().collect::<Vec<_>>().serialize(serializer)
    }

    pub fn deserialize<'de, D>(
        deserializer: D,
    ) -> Result<BTreeMap<CompletionLockedTargetV1, CompletionCapacityGrantId>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let entries = Vec::<(CompletionLockedTargetV1, CompletionCapacityGrantId)>::deserialize(
            deserializer,
        )?;
        let mut result = BTreeMap::new();
        for (key, value) in entries {
            if result.insert(key, value).is_some() {
                return Err(<D::Error as serde::de::Error>::custom(
                    "duplicate completion target lock",
                ));
            }
        }
        Ok(result)
    }
}

/// Deterministic deficit-round-robin key. Holding release behavior constant,
/// a continuously eligible guaranteed request is always ordered before burst
/// work and cannot be displaced by another authority's churn.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CompletionFairnessKeyV1 {
    pub policy_class: CompletionPolicyClassV1,
    pub round: u64,
    pub authority: KnowledgeHolderRef,
    pub admitted_sequence: u64,
    pub operation_key: ResourceOperationKey,
}

#[must_use]
pub fn deterministic_completion_fairness_order(
    acquisitions: impl IntoIterator<Item = CompletionLeaseAcquisitionV1>,
) -> Vec<CompletionLeaseAcquisitionId> {
    let mut values: Vec<_> = acquisitions
        .into_iter()
        .filter(|value| value.state == CompletionLeaseAcquisitionStateV1::Requested)
        .map(|value| {
            (
                CompletionFairnessKeyV1 {
                    policy_class: value.policy_class,
                    round: value.fairness_round,
                    authority: value.holder,
                    admitted_sequence: value.admitted_sequence,
                    operation_key: value.operation_key,
                },
                value.id,
            )
        })
        .collect();
    values.sort_by(|left, right| left.0.cmp(&right.0));
    values.into_iter().map(|(_, id)| id).collect()
}

const fn next_action(state: CompletionLeaseAcquisitionStateV1) -> &'static str {
    match state {
        CompletionLeaseAcquisitionStateV1::Requested
        | CompletionLeaseAcquisitionStateV1::PartiallyGranted => "await_grants",
        CompletionLeaseAcquisitionStateV1::FullyGranted => "prepare",
        CompletionLeaseAcquisitionStateV1::Preparing => "await_prepare",
        CompletionLeaseAcquisitionStateV1::PreparedAll => "activate",
        CompletionLeaseAcquisitionStateV1::Activated => "consume_or_complete",
        CompletionLeaseAcquisitionStateV1::Aborting => "release",
        CompletionLeaseAcquisitionStateV1::Released
        | CompletionLeaseAcquisitionStateV1::Expired => "none",
    }
}

const fn is_pending(state: CompletionLeaseAcquisitionStateV1) -> bool {
    matches!(
        state,
        CompletionLeaseAcquisitionStateV1::Requested
            | CompletionLeaseAcquisitionStateV1::PartiallyGranted
            | CompletionLeaseAcquisitionStateV1::FullyGranted
            | CompletionLeaseAcquisitionStateV1::Preparing
            | CompletionLeaseAcquisitionStateV1::PreparedAll
            | CompletionLeaseAcquisitionStateV1::Aborting
    )
}
