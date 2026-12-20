use crate::{
    CompletionLeaseAcquisitionId, CompletionLeaseBookV1, CompletionLockedTargetV1,
    PLUGIN_NAMESPACE, ResourceArchiveHeadStateV1, ResourceArchiveMaintenanceReceiptV1,
    ResourceArchiveRetentionHandleV1, ResourceTerminalRecordKeyV1, RunBudgetRevisionV1,
};
use canwu_api::{
    CapacityBookingId, DomainRecord, DomainRecordType, DomainRecordVersionRef,
    DomainValueKindClass, EntityRef, EvidenceRef, HandoffId, IdentityEvidenceDependenciesV1,
    ItineraryRevisionId, KnowledgeHolderRef, LegExecutionId, PayloadRequiredEvidenceContinuationV1,
    SimTime, TransportExecutionId,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Formatter};

/// Canonical resource plugin limits. A scenario may choose lower values.
///
/// Accounts, access grants, definitions, and unit revisions persist in live
/// buckets of their own ([`crate::ResourceLiveBucketV1`]), so a boundary
/// reads and writes the ones it touches and their budgets cost an ordinary
/// boundary nothing. Open demands, their reservations and allocation legs,
/// active transfers, leases, report grants, and observation heads stay in the
/// live root, which every changing boundary rewrites; their budgets bound
/// what each such boundary costs.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceLimitsV1 {
    /// Resource definition revisions, at most [`Self::MAX_DEFINITIONS`].
    pub max_definitions: usize,
    /// Unit revisions, at most [`Self::MAX_DEFINITIONS`].
    pub max_unit_revisions: usize,
    pub max_accounts: usize,
    pub max_demands: usize,
    pub max_transfers: usize,
    /// Most demands one allocation pass considers, at most
    /// [`Self::MAX_ALLOCATION_CANDIDATES`].
    pub max_allocation_candidates: usize,
    /// Consumption batch items ([`crate::ResourceConsumptionBatchRequestV1`])
    /// that settle in one boundary, at most
    /// [`Self::MAX_BATCH_ITEMS_PER_BOUNDARY`]; a batch larger than this is
    /// refused whole. A batch that fits alone but not beside the batches the
    /// boundary has settled is deferred, with a
    /// [`crate::ResourceIngressSkipReasonV1::BoundaryBudget`] event, to the
    /// next boundary at the same instant, where it settles: a boundary always
    /// settles its first batch.
    pub max_batch_items_per_boundary: usize,
    pub max_operation_outcomes: usize,
    pub max_reports_per_boundary: usize,
    pub max_observation_heads: usize,
    /// Hot terminal records the root may hold, and the most one archive
    /// commit selects. Room is measured on what an operation leaves: a
    /// refused operation needs one slot for its outcome, an applied one a
    /// slot for every terminal record it adds, and work no admitted lease
    /// certifies must leave the slots admitted leases reserve. The resource
    /// plugin skips a packet whose result does not fit, with an event, and
    /// records nothing; the same request settles when sent again once an
    /// archive commit, a released lease, or a batch member settling has made
    /// room. At most
    /// [`Self::MAX_ARCHIVE_CANDIDATES`]. It also fixes the number of hot
    /// terminal buckets ([`crate::resource_hot_terminal_bucket_count`]).
    /// A larger budget costs ordinary boundaries nothing; size it from the
    /// archive commit that clears it, which rewrites one bucket per record.
    pub max_archive_candidates: usize,
    /// Hot maintenance receipts of applied archive commits. Each of them is
    /// an archive candidate, so this must be at least
    /// `max_archive_candidates`; an archive commit then never fails for want
    /// of a receipt slot. The receipt of a stale commit is not counted.
    pub max_archive_maintenance_receipts: usize,
    pub max_dirty_demands: usize,
    pub max_due_entries: usize,
    pub max_state_bytes: usize,
    /// The archive horizon (G-140), or `None` for a root whose archive keeps
    /// every commit. Fixed at activation, so only a new campaign opts in.
    /// Omitted from the canonical encoding while `None`, so a root without
    /// it encodes as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_horizon: Option<crate::ResourceArchiveHorizonLimitsV1>,
}

impl ResourceLimitsV1 {
    pub const DEFAULT_ACTIVE_PER_SHARD: usize = 1_024;
    pub const HARD_ACTIVE_PER_SHARD: usize = 4_096;
    pub const MAX_SHARDS: usize = 64;
    pub const DEFAULT_SHARDS: usize = 8;
    pub const MAX_HOLDERS: usize = 1_024;
    pub const MAX_QUERY_PAGE: usize = 256;
    /// Hard maximum of `max_definitions` and `max_unit_revisions`.
    pub const MAX_DEFINITIONS: usize = 16_384;
    /// Hard maximum of `max_allocation_candidates` and `max_dirty_demands`.
    /// A pass allocates in its boundary, and its legs and reservations stay
    /// in the live root, which that boundary writes whole: about 0.1 ms and
    /// 2.2 KB of journal a demand in the 0.18.0 profile (0.13 to 0.25 s for
    /// 2,048 demands, 0.8 s for 8,192), so the canonical values stay 2,048.
    pub const MAX_ALLOCATION_CANDIDATES: usize = 16_384;
    /// Hard maximum of `max_batch_items_per_boundary`: eight full batches. A
    /// batch item costs its boundary about 0.5 ms and 13 KB of journal in the
    /// 0.18.0 profile, so a boundary at this bound takes about a second.
    pub const MAX_BATCH_ITEMS_PER_BOUNDARY: usize = 2_048;
    /// The canonical `max_batch_items_per_boundary`: what the canonical
    /// archive budget of 256 candidates holds at once
    /// ([`crate::RESOURCE_CONSUMPTION_BATCH_ITEM_RECORDS`] an item) beside
    /// one other lease's reserved receipts. A root that settles full batches
    /// of [`crate::MAX_RESOURCE_CONSUMPTION_BATCH_ITEMS`] raises both this
    /// and `max_archive_candidates`
    /// ([`crate::ResourceState::consumption_batch_can_fit`]).
    pub const CANONICAL_BATCH_ITEMS_PER_BOUNDARY: usize = 32;
    /// The canonical `max_operation_outcomes`.
    pub const MAX_HOT_RECEIPTS: usize = 8_192;
    /// Hard maximum of `max_operation_outcomes`: the operation outcomes the
    /// root may hold hot, at most one per hot terminal record.
    pub const MAX_OPERATION_OUTCOMES: usize = 16_384;
    /// Hard maximum of `max_archive_candidates` and of
    /// `max_archive_maintenance_receipts`: the hot terminal records the
    /// resource root may hold between two archive commits. It is what one
    /// archive commit carries ([`crate::MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS`]).
    ///
    /// Hot terminal records lie in bucket records of about
    /// [`crate::RESOURCE_HOT_TERMINAL_RECORDS_PER_BUCKET`] records each
    /// ([`crate::ResourceHotTerminalBucketV1`]), so a boundary that settles an
    /// operation reads and writes the live root and the buckets of the
    /// records it touches, whatever the backlog. What the backlog still costs
    /// is paid where it is handled: the boundary that applies an archive
    /// commit rewrites each bucket it empties once, the host application
    /// reads every hot record to prepare the commit, and a restore validates
    /// them all. The canonical value stays 256.
    pub const MAX_ARCHIVE_CANDIDATES: usize = 16_384;
    pub const MAX_HOT_RECORD_BYTES: usize = 65_536;
    pub const MAX_AUTHORITATIVE_STATE_BYTES: usize = 256 * 1024 * 1024;
    /// Most bytes of `max_state_bytes` that operations leave free for the
    /// root's own maintenance writes, which are not skipped: the receipt and
    /// retention handle a stale archive commit records (about 4 KB for a
    /// commit of sixteen pages, 13 KB for one of sixty-four) and the report
    /// scheduling state the report system persists. A root with a smaller
    /// cap reserves a quarter of it ([`Self::operation_state_bytes`]).
    pub const MAINTENANCE_STATE_BYTE_RESERVE: usize = 64 * 1024;

    #[must_use]
    pub const fn canonical() -> Self {
        Self {
            max_definitions: Self::MAX_DEFINITIONS,
            max_unit_revisions: Self::MAX_DEFINITIONS,
            // Accounts persist in live buckets, so only a pooled demand's
            // allocation pass, which reads every account, pays for them
            // (about 30 µs an account): the hard maximum serves a root that
            // draws on exact accounts and grants.
            max_accounts: Self::DEFAULT_ACTIVE_PER_SHARD * Self::DEFAULT_SHARDS,
            max_demands: Self::DEFAULT_ACTIVE_PER_SHARD * Self::DEFAULT_SHARDS,
            max_transfers: Self::DEFAULT_ACTIVE_PER_SHARD * Self::DEFAULT_SHARDS,
            max_allocation_candidates: 2_048,
            max_batch_items_per_boundary: Self::CANONICAL_BATCH_ITEMS_PER_BOUNDARY,
            max_operation_outcomes: Self::MAX_HOT_RECEIPTS,
            max_reports_per_boundary: 256,
            max_observation_heads: Self::MAX_HOLDERS * 4,
            max_archive_candidates: 256,
            max_archive_maintenance_receipts: 1_024,
            max_dirty_demands: 2_048,
            max_due_entries: Self::HARD_ACTIVE_PER_SHARD * Self::MAX_SHARDS,
            max_state_bytes: Self::MAX_AUTHORITATIVE_STATE_BYTES,
            archive_horizon: None,
        }
    }

    /// The state bytes an operation may leave the root at: `max_state_bytes`
    /// less the maintenance reserve, which is
    /// [`Self::MAINTENANCE_STATE_BYTE_RESERVE`] or a quarter of the cap,
    /// whichever is smaller. An operation whose result passes it records
    /// nothing; the resource plugin skips its packet as `root_limit`.
    #[must_use]
    pub const fn operation_state_bytes(self) -> usize {
        let quarter = self.max_state_bytes / 4;
        let reserve = if quarter < Self::MAINTENANCE_STATE_BYTE_RESERVE {
            quarter
        } else {
            Self::MAINTENANCE_STATE_BYTE_RESERVE
        };
        self.max_state_bytes - reserve
    }

    pub fn validate(self) -> Result<(), ResourceError> {
        if let Some(horizon) = self.archive_horizon {
            horizon.validate()?;
        }
        if self.max_definitions == 0
            || self.max_definitions > Self::MAX_DEFINITIONS
            || self.max_unit_revisions == 0
            || self.max_unit_revisions > Self::MAX_DEFINITIONS
            || self.max_accounts == 0
            || self.max_accounts > Self::HARD_ACTIVE_PER_SHARD * Self::MAX_SHARDS
            || self.max_demands == 0
            || self.max_demands > Self::HARD_ACTIVE_PER_SHARD * Self::MAX_SHARDS
            || self.max_transfers == 0
            || self.max_transfers > Self::HARD_ACTIVE_PER_SHARD * Self::MAX_SHARDS
            || self.max_allocation_candidates == 0
            || self.max_allocation_candidates > Self::MAX_ALLOCATION_CANDIDATES
            || self.max_batch_items_per_boundary == 0
            || self.max_batch_items_per_boundary > Self::MAX_BATCH_ITEMS_PER_BOUNDARY
            || self.max_operation_outcomes == 0
            || self.max_operation_outcomes > Self::MAX_OPERATION_OUTCOMES
            || self.max_reports_per_boundary == 0
            || self.max_reports_per_boundary > 256
            || self.max_observation_heads == 0
            || self.max_observation_heads > Self::MAX_HOLDERS * 4
            || self.max_archive_candidates == 0
            || self.max_archive_candidates > Self::MAX_ARCHIVE_CANDIDATES
            || self.max_archive_maintenance_receipts == 0
            || self.max_archive_maintenance_receipts > Self::MAX_ARCHIVE_CANDIDATES
            || self.max_dirty_demands == 0
            || self.max_dirty_demands > Self::MAX_ALLOCATION_CANDIDATES
            || self.max_due_entries == 0
            || self.max_due_entries > Self::HARD_ACTIVE_PER_SHARD * Self::MAX_SHARDS
            || self.max_state_bytes == 0
            || self.max_state_bytes > Self::MAX_AUTHORITATIVE_STATE_BYTES
        {
            return Err(ResourceError::LimitExceeded(
                "resource limits exceed the V1 hard maxima".to_owned(),
            ));
        }
        if self.max_archive_maintenance_receipts < self.max_archive_candidates {
            return Err(ResourceError::LimitExceeded(
                "resource archive maintenance receipt budget is below the archive candidate budget"
                    .to_owned(),
            ));
        }
        Ok(())
    }
}

impl Default for ResourceLimitsV1 {
    fn default() -> Self {
        Self::canonical()
    }
}

fn validate_namespaced(value: &str, label: &str) -> Result<(), ResourceError> {
    let valid_len = !value.is_empty() && value.len() <= 160;
    let valid_chars = value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':' | b'/')
    });
    let namespaced = value.contains(':');
    if !valid_len || !valid_chars || !namespaced {
        return Err(ResourceError::InvalidIdentifier(format!(
            "{label} must be a 1-160 byte namespaced identifier"
        )));
    }
    Ok(())
}

macro_rules! typed_id {
    ($name:ident, $label:literal) => {
        #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, ResourceError> {
                let value = value.into();
                validate_namespaced(&value, $label)?;
                Ok(Self(value))
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl Display for $name {
            fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                let value = String::deserialize(deserializer)?;
                Self::new(value).map_err(serde::de::Error::custom)
            }
        }
    };
}

typed_id!(ResourceDefinitionId, "resource definition");
typed_id!(ResourceDefinitionRevisionId, "resource definition revision");
typed_id!(ResourceUnitRevisionId, "resource unit revision");
typed_id!(
    ProtectedFloorPolicyRevisionId,
    "protected-floor policy revision"
);
typed_id!(ResourceAccountId, "resource account");
typed_id!(ResourceDemandId, "resource demand");
typed_id!(ResourceReservationId, "resource reservation");
typed_id!(ResourceAllocationLegId, "resource allocation leg");
typed_id!(ResourceTransferId, "resource transfer");
typed_id!(ResourceConsumptionId, "resource consumption");
typed_id!(ResourceConsumptionIntentId, "resource consumption intent");
typed_id!(ResourceLossId, "resource loss");
typed_id!(ResourceFulfillmentId, "resource fulfillment");
typed_id!(ResourceOperationOutcomeId, "resource operation outcome");
typed_id!(ResourceOperationKey, "resource operation key");
typed_id!(ResourceQualityId, "resource quality");
typed_id!(ResourceScopeId, "resource scope");
typed_id!(ResourceTieBreakKey, "resource tie-break key");
typed_id!(ResourceAlternativeGroupId, "resource alternative group");
typed_id!(ResourceReportGrantId, "resource report grant");
typed_id!(ResourceReportId, "resource report");
typed_id!(ResourceObservationHeadId, "resource observation head");
typed_id!(
    ResourceObservationAdapterRevisionId,
    "resource observation adapter revision"
);
typed_id!(ResourceAccessGrantId, "resource access grant");

/// Non-zero revision of a resource-owned dynamic record.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct ResourceRevision(u64);

impl ResourceRevision {
    pub const INITIAL: Self = Self(1);

    pub fn new(value: u64) -> Result<Self, ResourceError> {
        if value == 0 {
            return Err(ResourceError::InvalidRevision);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Result<Self, ResourceError> {
        Self::new(self.0.checked_add(1).ok_or(ResourceError::Overflow)?)
    }
}

impl<'de> Deserialize<'de> for ResourceRevision {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::new(u64::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// Immutable resource definition revision.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceDefinitionRevision {
    pub id: ResourceDefinitionRevisionId,
    pub resource: ResourceDefinitionId,
    pub revision: ResourceRevision,
    pub canonical_unit: ResourceUnitRevisionId,
    pub quality: ResourceQualityId,
    pub scope: ResourceScopeId,
    pub effective_from: SimTime,
    pub effective_until: Option<SimTime>,
    pub process_suitability: BTreeSet<String>,
    pub semantic_digest: String,
}

/// Immutable unit definition. Conversions require a separate explicit
/// revision; the resource ledger never converts implicitly.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceUnitRevision {
    pub id: ResourceUnitRevisionId,
    pub revision: ResourceRevision,
    pub symbol: String,
    pub scale_numerator: u64,
    pub scale_denominator: u64,
    pub semantic_digest: String,
}

/// Most protected-floor policy revisions one resource root may hold, whether
/// a scenario installed them or a custodian installed them at runtime.
///
/// [`ResourceState::install_protected_floor_policy`] refuses a revision past
/// the bound, and a runtime install past it settles as a recorded
/// `limit_exceeded` rejection. Every revision in the root is re-encoded with
/// it at each boundary that changes the root, so a host application keeps the
/// count small rather than near the bound.
///
/// The bound is one quota shared by every custodian, and it is below the
/// canonical account limit: more than this many accounts cannot each hold a
/// floor of different content at once. A custodian's demands keep the
/// revisions they cite in the root, so one custodian can fill the quota, and
/// every other custodian's install is then refused until revisions are
/// retired. A host application that lets holders set floors limits how many
/// distinct floors each may hold.
pub const MAX_PROTECTED_FLOOR_POLICY_REVISIONS: usize = 4_096;

/// Most override classes a content-addressed protected-floor policy revision
/// may name. Each class is 1 to 160 bytes.
pub const MAX_PROTECTED_FLOOR_OVERRIDE_CLASSES: usize = 16;

/// Identity prefix of a content-addressed protected-floor policy revision:
/// the id is this prefix followed by the revision's semantic digest.
pub const PROTECTED_FLOOR_POLICY_CONTENT_ID_PREFIX: &str = "resource:protected-floor:";

const PROTECTED_FLOOR_POLICY_CONTENT_DOMAIN: &str = "canwu.resource.protected-floor-policy.v1";
const MAX_PROTECTED_FLOOR_OVERRIDE_CLASS_BYTES: usize = 160;

/// What a content-addressed protected-floor policy revision commits to.
#[derive(Serialize)]
struct ProtectedFloorPolicyContentV1<'a> {
    revision: ResourceRevision,
    floor: u64,
    override_classes: &'a BTreeSet<String>,
}

/// Immutable policy that protects a floor in one account.
///
/// A revision is either authored or content-addressed. An authored revision
/// carries an identity and a digest its author chose, outside
/// [`PROTECTED_FLOOR_POLICY_CONTENT_ID_PREFIX`]; only
/// [`ResourceState::install_protected_floor_policy`] installs it, and it
/// stays in the root. A content-addressed revision, built by
/// [`Self::content_addressed`], derives both from `revision`, `floor`, and
/// `override_classes`, so its identity names exactly one content for the
/// whole run. That is the only kind a custodian installs at runtime, through
/// [`crate::ResourceProtectedFloorRequestV1::install`], and the only kind the
/// root retires, whoever installed it: it is removed once no account and no
/// demand in the root refers to it, and the same body installs it again.
///
/// Retirement removes the only copy of the body the engine holds. A demand
/// in the archive keeps the identity of the revision it cited, which names
/// one content but does not contain it. A host application that needs the
/// floor quantity and override classes an archived demand was admitted under
/// keeps the body itself.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProtectedFloorPolicyRevision {
    pub id: ProtectedFloorPolicyRevisionId,
    pub revision: ResourceRevision,
    pub floor: u64,
    pub override_classes: BTreeSet<String>,
    pub semantic_digest: String,
}

impl ProtectedFloorPolicyRevision {
    /// Builds the content-addressed revision for one floor quantity.
    ///
    /// `semantic_digest` is the canonical digest of `revision`, `floor`, and
    /// `override_classes`, and `id` is
    /// [`PROTECTED_FLOOR_POLICY_CONTENT_ID_PREFIX`] followed by that digest.
    /// Equal content gives the equal revision, so accounts may share one, and
    /// a different floor is always a different revision. `revision` is part
    /// of the content and otherwise free: a host application may number the
    /// floors it sets or keep [`ResourceRevision::INITIAL`].
    pub fn content_addressed(
        revision: ResourceRevision,
        floor: u64,
        override_classes: BTreeSet<String>,
    ) -> Result<Self, ResourceError> {
        if override_classes.len() > MAX_PROTECTED_FLOOR_OVERRIDE_CLASSES
            || override_classes.iter().any(|class| {
                class.is_empty() || class.len() > MAX_PROTECTED_FLOOR_OVERRIDE_CLASS_BYTES
            })
        {
            return Err(ResourceError::InvalidDefinition(
                "protected-floor policy override classes exceed their bounds".to_owned(),
            ));
        }
        let semantic_digest = canonical_digest(
            PROTECTED_FLOOR_POLICY_CONTENT_DOMAIN,
            &ProtectedFloorPolicyContentV1 {
                revision,
                floor,
                override_classes: &override_classes,
            },
        )?;
        Ok(Self {
            id: ProtectedFloorPolicyRevisionId::new(format!(
                "{PROTECTED_FLOOR_POLICY_CONTENT_ID_PREFIX}{semantic_digest}"
            ))?,
            revision,
            floor,
            override_classes,
            semantic_digest,
        })
    }

    /// Whether this revision's identity and digest are derived from its
    /// content, as [`Self::content_addressed`] builds them.
    #[must_use]
    pub fn is_content_addressed(&self) -> bool {
        self.id
            .as_str()
            .starts_with(PROTECTED_FLOOR_POLICY_CONTENT_ID_PREFIX)
            && Self::content_addressed(self.revision, self.floor, self.override_classes.clone())
                .is_ok_and(|canonical| &canonical == self)
    }
}

/// One authoritative balance. Available, reserved, and protected quantities
/// are derived through [`ResourceState::account_quantities`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceAccount {
    pub id: ResourceAccountId,
    pub revision: ResourceRevision,
    pub custodian: KnowledgeHolderRef,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub balance: u64,
    /// The most the account may hold, `None` for no bound. A credit above it
    /// is refused. Set when the account is created; afterwards only the host
    /// application changes it, with
    /// [`crate::ResourceOperationRequestV1::SetAccountCapacity`] queued
    /// through [`crate::enqueue_resource_account_capacity`].
    pub capacity: Option<u64>,
    pub protected_floor_policy: Option<ProtectedFloorPolicyRevisionId>,
    pub closed: bool,
    /// Host-declared place scope of the stock held by this account. The host
    /// sets it when installing the account and is the only one who changes
    /// it, with [`crate::ResourceOperationRequestV1::RescopeAccount`] queued
    /// through [`crate::enqueue_resource_account_rescope`]. It is never
    /// inferred, and no holder sets it: tracked `CreateAccount` commands
    /// cannot set it and a tracked command cannot rescope an account. Two
    /// accounts with the same declared scope may settle a transfer through
    /// [`crate::ResourceTransferDispositionV1::AcceptLocal`] without a
    /// transport execution. `None` declares no place, so local acceptance is
    /// unavailable for the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_scope: Option<ResourceScopeId>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartialFulfillmentPolicy {
    RejectPartial,
    AcceptPartial,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DemandStatus {
    Open,
    PartiallyFulfilled,
    Fulfilled,
    Cancelled,
    Expired,
    RejectedMinimum,
}

/// Selects which accounts may satisfy a demand during allocation.
///
/// `Pooled` preserves the historical deterministic account pool. `ExactAccounts`
/// restricts allocation to the listed, requester-custodied accounts. `Granted`
/// restricts allocation to listed accounts of another custodian that issued the
/// named [`ResourceAccessGrantV1`] to the requester.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceDemandSourcePolicyV1 {
    /// All open accounts with matching resource and unit may supply the demand.
    /// This does not grant the requester authority to transfer or consume them.
    #[default]
    Pooled,
    /// A nonempty, sorted, unique list of at most [`MAX_DEMAND_SOURCE_ACCOUNTS`]
    /// open accounts, each custodied by the requester with matching resource/unit.
    ExactAccounts(Vec<ResourceAccountId>),
    /// A nonempty, sorted, unique list of at most [`MAX_DEMAND_SOURCE_ACCOUNTS`]
    /// open accounts, each custodied by the grant's grantor, drawn under the
    /// named access grant. The requester must be the grantee, the demand
    /// window must lie inside the grant window, and allocation never reserves
    /// beyond the grant's remaining cap or falls back to other accounts.
    Granted {
        grant_id: ResourceAccessGrantId,
        accounts: Vec<ResourceAccountId>,
    },
}

impl ResourceDemandSourcePolicyV1 {
    /// Validates list ordering, uniqueness, and the configured source-count bound.
    pub(crate) fn validate_shape(&self) -> Result<(), ResourceError> {
        let accounts = match self {
            Self::Pooled => return Ok(()),
            Self::ExactAccounts(accounts) | Self::Granted { accounts, .. } => accounts,
        };
        if accounts.is_empty()
            || accounts.len() > MAX_DEMAND_SOURCE_ACCOUNTS
            || accounts.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(ResourceError::InvalidDefinition(
                "resource demand source accounts must be nonempty, bounded, sorted and unique"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// Returns whether an account ID is admitted by this policy.
    #[must_use]
    pub(crate) fn permits(&self, account: &ResourceAccountId) -> bool {
        match self {
            Self::Pooled => true,
            Self::ExactAccounts(accounts) | Self::Granted { accounts, .. } => {
                accounts.binary_search(account).is_ok()
            }
        }
    }

    /// The access grant a `Granted` policy draws on.
    #[must_use]
    pub fn access_grant(&self) -> Option<&ResourceAccessGrantId> {
        match self {
            Self::Granted { grant_id, .. } => Some(grant_id),
            Self::Pooled | Self::ExactAccounts(_) => None,
        }
    }
}

/// Maximum number of explicitly listed source accounts in one demand.
pub const MAX_DEMAND_SOURCE_ACCOUNTS: usize = 256;

/// Maximum number of access grants retained in one resource state. Grants,
/// including revoked ones, stay in the root for its life; they are not
/// archived. They persist in live buckets, so a boundary reads only the
/// grants it touches.
pub const MAX_RESOURCE_ACCESS_GRANTS: usize = 16_384;

/// Delegated access a grantor custodian gives a grantee over its stock of one
/// exact resource and unit revision.
///
/// The grant is the grantor's explicit consent: it is issued only by a
/// tracked command whose subject is `grantor_custodian`, and it cites the exact
/// application record that justifies it. It lets the grantee submit
/// [`ResourceDemandSourcePolicyV1::Granted`] demands against listed accounts
/// the grantor custodies, and lets the grantee's own completion lease debit the
/// resulting allocations, for at most `cap_quantity` inside
/// `valid_from..valid_until`. Who may grant whom, and why, stays application
/// authority.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceAccessGrantV1 {
    pub grant_id: ResourceAccessGrantId,
    pub grantor_custodian: KnowledgeHolderRef,
    pub grantee: KnowledgeHolderRef,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub cap_quantity: u64,
    pub valid_from: SimTime,
    /// Exclusive end of the grant window.
    pub valid_until: SimTime,
    pub authority_evidence: DomainRecordVersionRef,
}

impl ResourceAccessGrantV1 {
    /// Validates the self-contained shape of a grant.
    pub fn validate_shape(&self) -> Result<(), ResourceError> {
        if self.cap_quantity == 0
            || self.valid_from >= self.valid_until
            || self.grantor_custodian == self.grantee
        {
            return Err(ResourceError::InvalidDefinition(
                "resource access grant needs a positive cap, a nonempty window, and a grantee other than its grantor"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// Whether `at` lies inside the grant window.
    #[must_use]
    pub fn is_current_at(&self, at: SimTime) -> bool {
        self.valid_from <= at && at < self.valid_until
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceAccessGrantStatusV1 {
    Active,
    /// Revoked by its grantor before any reservation drew on it.
    Revoked,
}

/// Persisted access grant with its cap accounting.
///
/// `cap_quantity = remaining + reserved_quantity + debited_quantity` always
/// holds. Allocation under the grant moves quantity from remaining to
/// reserved; a debit (consumption or transfer start) of that allocation moves
/// it from reserved to debited, so each unit is charged exactly once. A
/// reservation that is released or expires returns its quantity to remaining,
/// because the stock never left the grantor's account; debited quantity stays
/// charged even if a transfer later returns it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceAccessGrantRecordV1 {
    pub grant: ResourceAccessGrantV1,
    pub revision: ResourceRevision,
    pub status: ResourceAccessGrantStatusV1,
    pub reserved_quantity: u64,
    pub debited_quantity: u64,
}

impl ResourceAccessGrantRecordV1 {
    /// Quantity the grant can still back.
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.grant
            .cap_quantity
            .saturating_sub(self.reserved_quantity)
            .saturating_sub(self.debited_quantity)
    }

    /// Whether any reservation drew on the grant; such a grant is irrevocable.
    #[must_use]
    pub fn is_drawn(&self) -> bool {
        self.reserved_quantity > 0 || self.debited_quantity > 0
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceDemand {
    pub id: ResourceDemandId,
    pub revision: ResourceRevision,
    pub requester: KnowledgeHolderRef,
    #[serde(default)]
    pub source_policy: ResourceDemandSourcePolicyV1,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub requested: u64,
    pub fulfilled: u64,
    pub minimum_useful: u64,
    pub partial_fulfillment: PartialFulfillmentPolicy,
    pub alternative_group: Option<ResourceAlternativeGroupId>,
    pub due_at: SimTime,
    pub expires_at: SimTime,
    pub priority: i32,
    pub tie_break: ResourceTieBreakKey,
    pub admitted_sequence: u64,
    pub protected_floor_policy: Option<ProtectedFloorPolicyRevisionId>,
    pub protection_override_class: Option<String>,
    pub status: DemandStatus,
    pub rejection_reason: Option<String>,
}

impl ResourceDemand {
    #[must_use]
    pub fn remainder(&self) -> u64 {
        self.requested.saturating_sub(self.fulfilled)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReservationStatus {
    Active,
    Consumed,
    Released,
    Expired,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceReservation {
    pub id: ResourceReservationId,
    pub revision: ResourceRevision,
    pub demand: ResourceDemandId,
    pub account: ResourceAccountId,
    pub allocation_leg: ResourceAllocationLegId,
    pub quantity: u64,
    pub status: ReservationStatus,
    pub operation_key: ResourceOperationKey,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AllocationLegStatus {
    Reserved,
    Consumed,
    Released,
    Expired,
}

/// Exact allocation result consumed by production, force supply, or another
/// independent resource consumer.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceAllocationLeg {
    pub id: ResourceAllocationLegId,
    pub revision: ResourceRevision,
    pub demand: ResourceDemandId,
    pub demand_revision: ResourceRevision,
    pub reservation: ResourceReservationId,
    pub account: ResourceAccountId,
    pub account_revision: ResourceRevision,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub quantity: u64,
    pub status: AllocationLegStatus,
    pub priority: i32,
    pub due_at: SimTime,
    pub tie_break: ResourceTieBreakKey,
    pub admitted_sequence: u64,
    pub operation_key: ResourceOperationKey,
    pub semantic_digest: String,
}

/// Compact exact reference suitable for cross-extension packets.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceAllocationLegVersionV1 {
    pub id: ResourceAllocationLegId,
    pub revision: ResourceRevision,
    pub account: ResourceAccountId,
    pub account_revision: ResourceRevision,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub quantity: u64,
    pub semantic_digest: String,
}

impl From<&ResourceAllocationLeg> for ResourceAllocationLegVersionV1 {
    fn from(value: &ResourceAllocationLeg) -> Self {
        Self {
            id: value.id.clone(),
            revision: value.revision,
            account: value.account.clone(),
            account_revision: value.account_revision,
            resource_revision: value.resource_revision.clone(),
            unit_revision: value.unit_revision.clone(),
            quantity: value.quantity,
            semantic_digest: value.semantic_digest.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceConsumptionIntentStatusV1 {
    Authorized,
    Retired,
}

/// Provider-owned authorization for one exact resource consumption. This
/// value lives inside the provider's exact domain payload; the resource
/// adapter accepts no inferred policy, string prefix, or equal-size demand.
/// Non-force providers expose these values in a top-level
/// `resource_consumption_intents` map keyed by intent ID. The active exact
/// current provider source, full allocation leg and completion lease must
/// match the request. The map is bounded by `ResourceLimitsV1::max_operation_outcomes`.
/// The provider owns authorization/retirement; this digest alone grants no authority.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceConsumptionIntentV1 {
    pub id: ResourceConsumptionIntentId,
    pub provider_plugin: String,
    pub demand: ResourceDemandId,
    pub demand_revision: ResourceRevision,
    pub allocation: ResourceAllocationLegVersionV1,
    pub account: ResourceAccountId,
    pub expected_account_revision: ResourceRevision,
    pub consumption_id: ResourceConsumptionId,
    pub operation_key: ResourceOperationKey,
    pub quantity: u64,
    pub status: ResourceConsumptionIntentStatusV1,
    pub semantic_digest: String,
}

impl ResourceConsumptionIntentV1 {
    pub fn seal(mut self) -> Result<Self, ResourceError> {
        self.semantic_digest.clear();
        self.semantic_digest =
            crate::canonical_digest("canwu.resource.consumption-intent.v1", &self)?;
        self.validate()?;
        Ok(self)
    }

    pub fn validate(&self) -> Result<(), ResourceError> {
        let mut detached = self.clone();
        let recorded = std::mem::take(&mut detached.semantic_digest);
        if self.provider_plugin.is_empty()
            || self.quantity == 0
            || self.quantity != self.allocation.quantity
            || self.account != self.allocation.account
            || recorded
                != crate::canonical_digest("canwu.resource.consumption-intent.v1", &detached)?
        {
            return Err(ResourceError::InvalidDefinition(
                "resource consumption intent is empty, inconsistent, or forged".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Transport execution is evidence and custody execution, not a second
/// material balance.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TransportExecutionLink {
    pub execution: TransportExecutionId,
    pub itinerary_revision: ItineraryRevisionId,
    pub leg_execution: Option<LegExecutionId>,
    pub handoff: Option<HandoffId>,
    pub capacity_booking: Option<CapacityBookingId>,
}

/// Most entries one transfer's link history holds
/// ([`ResourceTransfer::link_history`]).
///
/// Two of them are kept for the arrival and the return, which are always
/// admitted, so a transfer records at most fourteen in-transit links: its
/// dispatch and thirteen intermediate legs or handoffs. An intermediate
/// advance past that is a recorded `limit_exceeded` rejection.
pub const MAX_RESOURCE_TRANSFER_LINKS: usize = 16;

/// In-transit entries one transfer's link history holds at most: every entry
/// but the two kept for an arrival and a return.
pub(crate) const MAX_RESOURCE_TRANSFER_IN_TRANSIT_LINKS: usize = MAX_RESOURCE_TRANSFER_LINKS - 2;

/// One transport link a transfer recorded when it advanced: the progress it
/// advanced to, the link, and the exact transport evidence the advance cited.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceTransferLinkV1 {
    pub progress: crate::TransferProgressV1,
    pub transport: TransportExecutionLink,
    pub evidence: DomainRecordVersionRef,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceTransferState {
    PendingDispatch,
    InTransit,
    ArrivalPending,
    ReturnPending,
    Accepted,
    Lost,
    ExternalOutflowSettled,
    Cancelled,
    Returned,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceTransfer {
    pub id: ResourceTransferId,
    pub revision: ResourceRevision,
    pub source: ResourceAccountId,
    pub destination: Option<ResourceAccountId>,
    pub allocation_leg: ResourceAllocationLegId,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub quantity: u64,
    pub escrow: u64,
    pub accepted: u64,
    /// Escrow lost so far: by partial losses
    /// ([`crate::ResourceOperationRequestV1::RecordTransferLoss`]) while the
    /// transfer is open, and by a `Lose` disposition, which loses the rest.
    pub lost: u64,
    pub returned: u64,
    pub external_outflow: u64,
    pub state: ResourceTransferState,
    /// The current transport link: the last entry of `link_history`.
    pub transport: Option<TransportExecutionLink>,
    /// Empty while the transfer is open: its transport evidence is the
    /// evidence of its `link_history`, which an open transfer keeps as a
    /// payload-required dependency. Once it is terminal, the evidence of its
    /// terminal disposition.
    pub exact_evidence: Vec<DomainRecordVersionRef>,
    /// Every transport link the transfer recorded, in the order it advanced,
    /// each with the evidence its advance cited, at most
    /// [`MAX_RESOURCE_TRANSFER_LINKS`]. It is kept through completion and
    /// into the archive. Omitted from the canonical encoding while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link_history: Vec<ResourceTransferLinkV1>,
    pub completion_acquisition: CompletionLeaseAcquisitionId,
    pub operation_key: ResourceOperationKey,
    pub terminal_sequence: u64,
    /// Access grant under which the grantee started this transfer out of the
    /// grantor's account. The grantee, not the source custodian, then controls
    /// its cancellation, return, and loss. `None` for ordinary transfers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_grant: Option<ResourceAccessGrantId>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsumptionStatus {
    Settled,
    Reversed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceConsumption {
    pub id: ResourceConsumptionId,
    pub revision: ResourceRevision,
    pub account: ResourceAccountId,
    pub allocation_leg: ResourceAllocationLegId,
    pub demand: ResourceDemandId,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub quantity: u64,
    pub consumer_evidence: DomainRecordVersionRef,
    pub completion_acquisition: CompletionLeaseAcquisitionId,
    pub status: ConsumptionStatus,
    pub operation_key: ResourceOperationKey,
    /// The fulfillment this consumption recorded on its demand, so a reader
    /// of the consumption attaches it by identity
    /// ([`crate::ResourceRootReader::attach`] follows it) instead of
    /// searching every hot fulfillment.
    pub fulfillment: ResourceFulfillmentId,
    pub semantic_digest: String,
    pub terminal_sequence: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceConsumptionVersionV1 {
    pub id: ResourceConsumptionId,
    pub revision: ResourceRevision,
    pub account: ResourceAccountId,
    pub allocation_leg: ResourceAllocationLegId,
    pub quantity: u64,
    pub consumer_evidence: DomainRecordVersionRef,
    pub semantic_digest: String,
}

impl From<&ResourceConsumption> for ResourceConsumptionVersionV1 {
    fn from(value: &ResourceConsumption) -> Self {
        Self {
            id: value.id.clone(),
            revision: value.revision,
            account: value.account.clone(),
            allocation_leg: value.allocation_leg.clone(),
            quantity: value.quantity,
            consumer_evidence: value.consumer_evidence.clone(),
            semantic_digest: value.semantic_digest.clone(),
        }
    }
}

/// Terminal loss evidence. Exactly one of `account` (an account-level loss
/// settled by [`crate::ResourceOperationRequestV1::RecordLoss`]) or `transfer`
/// (transfer escrow: part of it settled by
/// [`crate::ResourceOperationRequestV1::RecordTransferLoss`] while the
/// transfer stays open, or the rest of it by a `Lose` disposition) is
/// present. A transfer may have several losses; each names the transfer, and
/// the transfer's `lost` totals them.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceLoss {
    pub id: ResourceLossId,
    pub revision: ResourceRevision,
    pub account: Option<ResourceAccountId>,
    pub transfer: Option<ResourceTransferId>,
    pub resource_revision: ResourceDefinitionRevisionId,
    pub unit_revision: ResourceUnitRevisionId,
    pub quantity: u64,
    pub cause: EvidenceRef,
    pub operation_key: ResourceOperationKey,
    pub terminal_sequence: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FulfillmentStatus {
    Partial,
    Complete,
    RejectedMinimum,
    Cancelled,
    Expired,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceFulfillment {
    pub id: ResourceFulfillmentId,
    pub revision: ResourceRevision,
    pub demand: ResourceDemandId,
    pub allocation_legs: Vec<ResourceAllocationLegId>,
    pub consumed_quantity: u64,
    pub remainder: u64,
    pub status: FulfillmentStatus,
    pub rejection_reason: Option<String>,
    pub operation_key: ResourceOperationKey,
    pub semantic_digest: String,
    pub terminal_sequence: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceFulfillmentVersionV1 {
    pub id: ResourceFulfillmentId,
    pub revision: ResourceRevision,
    pub demand: ResourceDemandId,
    pub consumed_quantity: u64,
    pub remainder: u64,
    pub status: FulfillmentStatus,
    pub operation_key: ResourceOperationKey,
    pub semantic_digest: String,
}

impl From<&ResourceFulfillment> for ResourceFulfillmentVersionV1 {
    fn from(value: &ResourceFulfillment) -> Self {
        Self {
            id: value.id.clone(),
            revision: value.revision,
            demand: value.demand.clone(),
            consumed_quantity: value.consumed_quantity,
            remainder: value.remainder,
            status: value.status,
            operation_key: value.operation_key.clone(),
            semantic_digest: value.semantic_digest.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceOperationStatus {
    Applied,
    Rejected,
    Duplicate,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceOperationKind {
    CreateAccount,
    SubmitDemand,
    AmendDemand,
    Allocate,
    Consume,
    BeginTransfer,
    AdvanceTransfer,
    CancelTransfer,
    CompleteTransfer,
    Credit,
    ExternalOutflow,
    SetProtectedFloor,
    CancelDemand,
    Observation,
    CompletionLease,
    /// A loss: of account stock settled in place
    /// ([`crate::ResourceOperationRequestV1::RecordLoss`]), or of part of a
    /// transfer's escrow while the transfer stays open
    /// ([`crate::ResourceOperationRequestV1::RecordTransferLoss`]).
    Loss,
    /// Atomic start of two transfer legs under one operation outcome.
    BeginExchange,
    /// A grantor custodian issues a delegated access grant.
    IssueAccessGrant,
    /// A grantor custodian revokes an access grant nothing has drawn on.
    RevokeAccessGrant,
    /// Several consumptions under one completion lease
    /// ([`crate::ResourceConsumptionBatchRequestV1`]). The batch outcome
    /// totals the applied items; each item has an outcome of its own.
    ConsumeBatch,
    /// The host application changes an account's place scope
    /// ([`crate::ResourceOperationRequestV1::RescopeAccount`]).
    RescopeAccount,
    /// The host application changes an account's capacity
    /// ([`crate::ResourceOperationRequestV1::SetAccountCapacity`]).
    SetAccountCapacity,
    /// The host application revises the run budget
    /// ([`crate::ResourceOperationRequestV1::ReviseRunBudget`]).
    ReviseRunBudget,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceOperationOutcome {
    pub id: ResourceOperationOutcomeId,
    pub revision: ResourceRevision,
    pub operation_key: ResourceOperationKey,
    pub request_digest: String,
    pub kind: ResourceOperationKind,
    pub status: ResourceOperationStatus,
    pub quantity: u64,
    pub remainder: u64,
    pub result_ref: Option<ResourceRecordRefV1>,
    /// Transfer identities named by the request, in request order. Only a
    /// [`ResourceOperationKind::BeginExchange`] outcome carries them, for
    /// both applied and rejected exchanges; every other outcome keeps it
    /// empty and omits it from its canonical encoding.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cited_transfers: Vec<ResourceTransferId>,
    pub rejection_code: Option<String>,
    pub rejection_reason: Option<String>,
    pub exact_evidence: Vec<DomainRecordVersionRef>,
    pub semantic_digest: String,
    pub sequence: u64,
}

impl ResourceOperationOutcome {
    /// Validate the self-contained identity and terminal semantics of an
    /// operation outcome. The request body is intentionally not retained in
    /// the compact outcome, so the request digest and deterministic outcome
    /// id are the binding that survives archive compaction.
    pub fn validate(&self) -> Result<(), ResourceError> {
        let expected_id =
            canonical_operation_outcome_id(&self.operation_key, &self.request_digest)?;
        let mut detached = self.clone();
        let semantic_digest = std::mem::take(&mut detached.semantic_digest);
        if self.id != expected_id
            || self.revision != ResourceRevision::INITIAL
            || self.sequence == 0
            || semantic_digest.len() != 64
            || semantic_digest
                != crate::canonical_digest("canwu.resource.operation-outcome.v1", &detached)?
            || !is_canonical_hex(&self.request_digest)
        {
            return Err(ResourceError::InvalidDefinition(
                "resource operation outcome identity or digest is invalid".to_owned(),
            ));
        }

        match self.status {
            ResourceOperationStatus::Applied => {
                if self.rejection_code.is_some() || self.rejection_reason.is_some() {
                    return Err(ResourceError::InvalidDefinition(
                        "applied resource outcome carries rejection details".to_owned(),
                    ));
                }
            }
            ResourceOperationStatus::Rejected => {
                if self.quantity != 0
                    || self.result_ref.is_some()
                    || !self.exact_evidence.is_empty()
                    || self.rejection_code.as_deref().is_none_or(str::is_empty)
                    || self.rejection_reason.as_deref().is_none_or(str::is_empty)
                {
                    return Err(ResourceError::InvalidDefinition(
                        "rejected resource outcome is not a deterministic zero-result closure"
                            .to_owned(),
                    ));
                }
            }
            ResourceOperationStatus::Duplicate => {
                return Err(ResourceError::InvalidDefinition(
                    "duplicate resource outcomes are not persisted terminal records".to_owned(),
                ));
            }
        }

        // A rejected exchange cites exactly what its request named, even a
        // malformed pair; an applied exchange always created two transfers.
        let citations_ok = if self.kind == ResourceOperationKind::BeginExchange {
            self.cited_transfers.len() == 2
                && (self.status != ResourceOperationStatus::Applied
                    || self.cited_transfers[0] != self.cited_transfers[1])
        } else {
            self.cited_transfers.is_empty()
        };
        if !citations_ok {
            return Err(ResourceError::InvalidDefinition(
                "resource operation outcome transfer citations do not match its operation kind"
                    .to_owned(),
            ));
        }

        if self.status == ResourceOperationStatus::Applied
            && !result_ref_matches_kind(
                self.kind,
                self.operation_key.as_str(),
                self.result_ref.as_ref(),
            )
        {
            return Err(ResourceError::InvalidDefinition(
                "resource operation outcome result reference does not match its operation kind"
                    .to_owned(),
            ));
        }

        let evidence_count = self.exact_evidence.len();
        let evidence_shape_ok = self.status != ResourceOperationStatus::Applied
            || match self.kind {
                ResourceOperationKind::Consume
                | ResourceOperationKind::ExternalOutflow
                | ResourceOperationKind::ConsumeBatch => evidence_count == 1,
                ResourceOperationKind::AdvanceTransfer => evidence_count == 1,
                // A production credit keeps its source and an external
                // inflow its evidence; a rescope keeps the evidence of the
                // move, a capacity change the evidence of the works, and a
                // budget revision the evidence of the authority that ended
                // or began.
                ResourceOperationKind::Credit
                | ResourceOperationKind::RescopeAccount
                | ResourceOperationKind::SetAccountCapacity
                | ResourceOperationKind::ReviseRunBudget => evidence_count == 1,
                ResourceOperationKind::Loss => evidence_count <= 1,
                ResourceOperationKind::BeginExchange | ResourceOperationKind::RevokeAccessGrant => {
                    evidence_count == 0
                }
                ResourceOperationKind::IssueAccessGrant => evidence_count == 1,
                ResourceOperationKind::CompletionLease => {
                    completion_evidence_shape(self.operation_key.as_str(), evidence_count)
                }
                _ => true,
            };
        if !evidence_shape_ok {
            return Err(ResourceError::InvalidDefinition(
                "resource operation outcome evidence is not canonical for its operation kind"
                    .to_owned(),
            ));
        }
        Ok(())
    }
}

pub(crate) fn canonical_operation_outcome_id(
    operation_key: &ResourceOperationKey,
    request_digest: &str,
) -> Result<ResourceOperationOutcomeId, ResourceError> {
    if !is_canonical_hex(request_digest) {
        return Err(ResourceError::InvalidDefinition(
            "resource operation request digest is not canonical hexadecimal".to_owned(),
        ));
    }
    ResourceOperationOutcomeId::new(format!(
        "resource:outcome:{}:{}",
        operation_key.as_str().replace(':', "-"),
        &request_digest[..16]
    ))
}

fn is_canonical_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn result_ref_matches_kind(
    kind: ResourceOperationKind,
    operation_key: &str,
    result_ref: Option<&ResourceRecordRefV1>,
) -> bool {
    match kind {
        ResourceOperationKind::Allocate => {
            result_ref.is_none_or(|value| matches!(value, ResourceRecordRefV1::AllocationLeg(_)))
        }
        ResourceOperationKind::Consume => {
            matches!(result_ref, Some(ResourceRecordRefV1::Consumption(_)))
        }
        ResourceOperationKind::BeginTransfer
        | ResourceOperationKind::AdvanceTransfer
        | ResourceOperationKind::CancelTransfer => {
            matches!(result_ref, Some(ResourceRecordRefV1::Transfer(_)))
        }
        ResourceOperationKind::CompleteTransfer => matches!(
            result_ref,
            Some(ResourceRecordRefV1::Transfer(_) | ResourceRecordRefV1::Loss(_))
        ),
        ResourceOperationKind::Loss => matches!(result_ref, Some(ResourceRecordRefV1::Loss(_))),
        ResourceOperationKind::BeginExchange | ResourceOperationKind::ConsumeBatch => {
            result_ref.is_none()
        }
        ResourceOperationKind::CompletionLease => {
            let Some(suffix) = operation_key.strip_prefix("resource:completion:") else {
                return false;
            };
            let operation = suffix.split(':').next().unwrap_or_default();
            match operation {
                "grant" | "prepare" | "expire" => result_ref.is_none(),
                "participant-expire" => {
                    result_ref.is_none_or(|value| matches!(value, ResourceRecordRefV1::Lease(_)))
                }
                "acquire"
                | "lease"
                | "activate"
                | "abort"
                | "release"
                | "participant-grant"
                | "participant-prepare"
                | "participant-consume"
                | "participant-complete"
                | "participant-release" => {
                    matches!(result_ref, Some(ResourceRecordRefV1::Lease(_)))
                }
                _ => false,
            }
        }
        ResourceOperationKind::CreateAccount
        | ResourceOperationKind::SubmitDemand
        | ResourceOperationKind::AmendDemand
        | ResourceOperationKind::SetProtectedFloor
        | ResourceOperationKind::CancelDemand
        | ResourceOperationKind::Observation
        | ResourceOperationKind::IssueAccessGrant
        | ResourceOperationKind::RevokeAccessGrant
        | ResourceOperationKind::RescopeAccount
        | ResourceOperationKind::SetAccountCapacity
        | ResourceOperationKind::ReviseRunBudget => result_ref.is_none(),
        ResourceOperationKind::Credit | ResourceOperationKind::ExternalOutflow => {
            result_ref.is_none()
        }
    }
}

fn completion_evidence_shape(operation_key: &str, evidence_count: usize) -> bool {
    let Some(suffix) = operation_key.strip_prefix("resource:completion:") else {
        return false;
    };
    let operation = suffix.split(':').next().unwrap_or_default();
    match operation {
        // Both keep the eligibility envelope's exact evidence, of any size.
        "acquire" | "lease" => true,
        "participant-grant"
        | "participant-prepare"
        | "participant-consume"
        | "participant-release" => evidence_count == 1,
        "activate"
        | "abort"
        | "grant"
        | "prepare"
        | "expire"
        | "release"
        | "participant-complete"
        | "participant-expire" => evidence_count == 0,
        _ => false,
    }
}

/// Exact acknowledgement packet used by independent consumers.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceOperationOutcomeVersionV1 {
    pub id: ResourceOperationOutcomeId,
    pub revision: ResourceRevision,
    pub operation_key: ResourceOperationKey,
    pub status: ResourceOperationStatus,
    pub quantity: u64,
    pub remainder: u64,
    pub result_ref: Option<ResourceRecordRefV1>,
    pub semantic_digest: String,
}

impl From<&ResourceOperationOutcome> for ResourceOperationOutcomeVersionV1 {
    fn from(value: &ResourceOperationOutcome) -> Self {
        Self {
            id: value.id.clone(),
            revision: value.revision,
            operation_key: value.operation_key.clone(),
            status: value.status,
            quantity: value.quantity,
            remainder: value.remainder,
            result_ref: value.result_ref.clone(),
            semantic_digest: value.semantic_digest.clone(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ResourceRecordRefV1 {
    AllocationLeg(ResourceAllocationLegId),
    Consumption(ResourceConsumptionId),
    Transfer(ResourceTransferId),
    Fulfillment(ResourceFulfillmentId),
    Loss(ResourceLossId),
    Outcome(ResourceOperationOutcomeId),
    Lease(CompletionLeaseAcquisitionId),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ConservationTotalsV1 {
    pub opening_balances: u128,
    pub opening_active_escrow: u128,
    pub admitted_production: u128,
    pub external_inflow: u128,
    pub admitted_consumption: u128,
    pub admitted_loss: u128,
    pub external_outflow: u128,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AccountQuantitiesV1 {
    pub authoritative_balance: u64,
    pub available: u64,
    pub reserved: u64,
    pub protected: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceReportGrantV1 {
    pub id: ResourceReportGrantId,
    pub holder: KnowledgeHolderRef,
    pub scope: ResourceScopeId,
    pub accounts: BTreeSet<ResourceAccountId>,
    pub demands: BTreeSet<ResourceDemandId>,
    pub include_transfer_details: bool,
    pub confidence_per_mille: u16,
    pub cadence_minutes: u64,
    pub delay_minutes: u64,
}

/// Canonical authoritative resource root. Nested records retain their own
/// exact revisions.
///
/// It persists as its live root, the domain record `resource:runtime:v1`,
/// one record per hot terminal bucket, and one per live bucket (see
/// [`crate::ResourceLiveRootV1`] and [`ResourceState::into_records`]). A
/// boundary works on the live root with only the bucketed records it reads
/// attached: `hot_terminal` counts every hot terminal record, and `live`
/// every account, access grant, definition, and unit revision that is not
/// attached.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceState {
    pub format_version: u32,
    pub state_revision: ResourceRevision,
    #[serde(rename = "canwu_payload_required_evidence_continuation")]
    pub continuation: PayloadRequiredEvidenceContinuationV1,
    /// The record versions the live root's held completion state and
    /// observation heads cite, declared identity-only so that a seal and a
    /// continuation checkpoint keep proof that they exist
    /// ([`Self::computed_identity_evidence`]). The hot terminal records
    /// declare theirs on their buckets ([`crate::ResourceHotTerminalBucketV1`]).
    #[serde(rename = "canwu_identity_evidence_dependencies")]
    pub identity_evidence: IdentityEvidenceDependenciesV1,
    pub limits: ResourceLimitsV1,
    pub definitions: BTreeMap<ResourceDefinitionRevisionId, ResourceDefinitionRevision>,
    pub units: BTreeMap<ResourceUnitRevisionId, ResourceUnitRevision>,
    pub protected_floor_policies:
        BTreeMap<ProtectedFloorPolicyRevisionId, ProtectedFloorPolicyRevision>,
    pub accounts: BTreeMap<ResourceAccountId, ResourceAccount>,
    pub demands: BTreeMap<ResourceDemandId, ResourceDemand>,
    pub reservations: BTreeMap<ResourceReservationId, ResourceReservation>,
    pub allocation_legs: BTreeMap<ResourceAllocationLegId, ResourceAllocationLeg>,
    pub transfers: BTreeMap<ResourceTransferId, ResourceTransfer>,
    pub consumptions: BTreeMap<ResourceConsumptionId, ResourceConsumption>,
    pub losses: BTreeMap<ResourceLossId, ResourceLoss>,
    pub fulfillments: BTreeMap<ResourceFulfillmentId, ResourceFulfillment>,
    pub outcomes: BTreeMap<ResourceOperationKey, ResourceOperationOutcome>,
    pub report_grants: BTreeMap<ResourceReportGrantId, ResourceReportGrantV1>,
    /// Delegated access grants, bounded by [`MAX_RESOURCE_ACCESS_GRANTS`].
    /// Omitted from the canonical encoding while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access_grants: BTreeMap<ResourceAccessGrantId, ResourceAccessGrantRecordV1>,
    pub observation_heads: BTreeMap<ResourceObservationHeadId, crate::ResourceObservationHeadV1>,
    pub observation_head_by_grant: BTreeMap<ResourceReportGrantId, ResourceObservationHeadId>,
    #[serde(default)]
    pub report_dirty_grants: BTreeSet<ResourceReportGrantId>,
    #[serde(default)]
    pub report_due_index: BTreeMap<i64, BTreeSet<ResourceReportGrantId>>,
    #[serde(default)]
    pub report_cursor: Option<ResourceReportGrantId>,
    pub run_budget: RunBudgetRevisionV1,
    pub completion_leases: CompletionLeaseBookV1,
    pub external_completion_participants: crate::ExternalCompletionParticipantBookV1,
    /// Named mandatory report reservations retained until the exact holder
    /// grant has published its terminal observation.
    #[serde(default)]
    pub completion_report_reservations:
        BTreeMap<CompletionLeaseAcquisitionId, BTreeSet<ResourceReportGrantId>>,
    #[serde(default)]
    pub completion_report_ready: BTreeMap<CompletionLeaseAcquisitionId, ResourceRevision>,
    pub demand_due_index: BTreeMap<SimTime, BTreeSet<ResourceDemandId>>,
    pub demand_expiry_index: BTreeMap<SimTime, BTreeSet<ResourceDemandId>>,
    pub reservation_by_demand: BTreeMap<ResourceDemandId, BTreeSet<ResourceReservationId>>,
    pub dirty_demands: BTreeSet<ResourceDemandId>,
    pub active_transfers: BTreeSet<ResourceTransferId>,
    pub terminal_archive_candidates: BTreeMap<u64, ResourceTerminalRecordKeyV1>,
    /// The archive queue: terminal records waiting for archive-candidate
    /// room. They are ended external completion participants
    /// (`ExternalCompletionParticipant` keys) and the outcomes of external
    /// participant steps (`Outcome` keys): a grant's later steps (prepare,
    /// consume, completion, release, applied, refused, or a late no-op)
    /// while the participant is live or its record is still in the live
    /// root, and an expiry that ends participants. Each is keyed by the
    /// terminal sequence it took when it settled. A participant's steps
    /// settle on time whatever the room; its record (once its reports
    /// settle) and those steps' outcomes join this queue, and become archive candidates
    /// under the same sequence, oldest first, as room frees: after each
    /// applied operation and production output batch, report settlement,
    /// the end of an expiry tick, and an applied archive commit. A waiting
    /// record stays in the live root, where every reader of the participant
    /// finds it; it is not a hot terminal record and does not count against
    /// the candidate budget. While records wait, promotion keeps the room
    /// full, so work that needs a free slot is skipped until the queue
    /// drains. Omitted from the canonical encoding while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub terminal_archive_waiting: BTreeMap<u64, ResourceTerminalRecordKeyV1>,
    pub archive_head: ResourceArchiveHeadStateV1,
    pub archive_retention_handles: BTreeMap<String, ResourceArchiveRetentionHandleV1>,
    pub archive_maintenance_receipts: BTreeMap<u64, ResourceArchiveMaintenanceReceiptV1>,
    pub conservation: ConservationTotalsV1,
    pub next_admitted_sequence: u64,
    /// Counts and aggregates over every hot terminal record, attached or
    /// not. Every rule that counts hot terminal records reads it.
    pub hot_terminal: crate::ResourceHotTerminalLedgerV1,
    /// Counts and totals over the accounts, access grants, definitions, unit
    /// revisions, custodian indexes, and run budget partitions and their
    /// admission epochs that are not attached. Every rule that counts or
    /// totals them reads it beside the attached records.
    pub live: crate::ResourceLiveLedgerV1,
    /// The accounts each custodian holds, for the attached custodians
    /// ([`crate::ResourceCustodianAccountsV1`]). A live root holds none:
    /// they persist in live buckets.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "custodian_account_sets"
    )]
    pub custodian_accounts: BTreeMap<KnowledgeHolderRef, BTreeSet<ResourceAccountId>>,
    /// The run budget partitions this partial state resolved without holding
    /// them. Never persisted; see [`Self::partition`].
    #[serde(skip)]
    pub(crate) partition_probes: crate::root::PartitionProbes,
    /// What the plugin keeps for the boundary it settles on this state
    /// (G-142). Never persisted; see [`crate::settle`].
    #[serde(skip)]
    pub(crate) settling: crate::settle::BoundarySettling,
    /// The undo log of the operation this state is settling (G-144). Never
    /// persisted, equal to any other, and empty in every clone; see
    /// [`crate::undo`].
    #[serde(skip)]
    pub(crate) undo: crate::undo::OperationUndo,
    /// The archive horizon's state (G-140): absent until the first archive
    /// commit applied under [`ResourceLimitsV1::archive_horizon`], and always
    /// absent without that limit. Omitted from the canonical encoding while
    /// `None`. Constant in size, but for an open advance's kept carry set
    /// ([`crate::ResourceArchiveCarryV1`]), which places every pinned key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_horizon: Option<crate::ResourceArchiveHorizonStateV1>,
}

// A holder is not a JSON object key: persist the index as entries in
// ascending holder order, refusing an empty set, a duplicate, or another
// order, so the index has one encoding.
mod custodian_account_sets {
    use super::{BTreeMap, BTreeSet, KnowledgeHolderRef, ResourceAccountId};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S>(
        value: &BTreeMap<KnowledgeHolderRef, BTreeSet<ResourceAccountId>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        value.iter().collect::<Vec<_>>().serialize(serializer)
    }

    pub fn deserialize<'de, D>(
        deserializer: D,
    ) -> Result<BTreeMap<KnowledgeHolderRef, BTreeSet<ResourceAccountId>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let entries =
            Vec::<(KnowledgeHolderRef, BTreeSet<ResourceAccountId>)>::deserialize(deserializer)?;
        let mut index = BTreeMap::new();
        for (holder, accounts) in entries {
            if accounts.is_empty()
                || index
                    .last_key_value()
                    .is_some_and(|(last, _): (&KnowledgeHolderRef, _)| last >= &holder)
            {
                return Err(serde::de::Error::custom(
                    "custodian account sets must be nonempty and strictly ascending",
                ));
            }
            index.insert(holder, accounts);
        }
        Ok(index)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ResourceRuntimeRecord;

impl DomainRecordType for ResourceRuntimeRecord {
    type Payload = crate::ResourceLiveRootV1;
    type Class = DomainValueKindClass;

    const NAMESPACE: &'static str = PLUGIN_NAMESPACE;
    const NAME: &'static str = "runtime";
}

#[must_use]
pub fn resource_runtime_reference() -> canwu_api::TypedDomainRecordRef<ResourceRuntimeRecord> {
    canwu_api::TypedDomainRecordRef::new("resource:runtime:v1")
}

impl ResourceState {
    /// The live root record of a state that holds no bucketed record: no
    /// hot terminal record, account, access grant, definition, unit
    /// revision, run budget partition, or admission epoch. Any other root persists as several records
    /// ([`Self::into_records`]); this refuses it.
    pub fn into_record(self) -> Result<DomainRecord, canwu_api::CanwuError> {
        if self.hot_terminal.records != 0
            || !self.terminal_archive_candidates.is_empty()
            || !self.live_records_attached()
            || !self.accounts.is_empty()
            || !self.access_grants.is_empty()
            || !self.definitions.is_empty()
            || !self.units.is_empty()
            || !self.custodian_accounts.is_empty()
            || !self.run_budget.partitions.is_empty()
            || !self.completion_leases.epochs.is_empty()
        {
            return Err(canwu_api::CanwuError::new(
                canwu_api::ErrorCode::InvalidDomainRecord,
                "the resource root holds bucketed records: install it with into_records",
            ));
        }
        let mut records = self.into_records()?;
        Ok(records.remove(0))
    }

    /// Recomputes both evidence declarations of the live root: the
    /// payload-required continuation and the identity-only dependencies.
    pub(crate) fn refresh_continuation(&mut self) {
        self.continuation = self.computed_continuation();
        self.identity_evidence = self.computed_identity_evidence();
    }

    /// The identity-only evidence dependencies of the live root: every
    /// external record version a completion lease grant in the live root
    /// locks; for each external participant the live root holds that is not
    /// a hot archive candidate (live, awaiting its holder reports, or waiting
    /// in the archive queue), its coordinator source and the external record
    /// versions its own grant locks; the exact evidence of every outcome
    /// waiting in the archive queue; and the source versions of every
    /// observation head. Initial-scenario versions are left out.
    ///
    /// Each is a version the plugin required to be current when it recorded
    /// it, so each still exists. An activation certificate's locked targets
    /// are left out: a local lease's are its grants' targets, and an external
    /// participant's certificate also names the targets of the coordinator's
    /// own grants, which the resource never proved and the coordinator may
    /// have superseded before the certificate arrived.
    ///
    /// A participant or outcome that is a hot archive candidate is left out:
    /// its bucket declares its evidence with the rest of its hot terminal
    /// evidence. A partial state therefore computes what the whole state
    /// does.
    #[must_use]
    pub fn computed_identity_evidence(&self) -> IdentityEvidenceDependenciesV1 {
        let hot_participants = self
            .terminal_archive_candidates
            .values()
            .filter_map(|key| match key {
                ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(id) => Some(id),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let leases = &self.completion_leases;
        let participants = &self.external_completion_participants;
        let lease_versions = leases
            .grants
            .values()
            .flat_map(|grant| external_record_versions(&grant.target_versions));
        // `grants` holds only live participants: a released, expired, or
        // rejected one leaves it for `terminal_grants` in the operation that
        // ends it, and its bucket declares it once it is a hot
        // archive candidate. The state filter only guards a root assembled
        // by hand, which validation refuses. A terminal participant that is
        // not a candidate yet (awaiting its report, or waiting for archive
        // room in `terminal_archive_waiting`) stays in the live root, so it
        // declares here, and so does a waiting outcome's exact evidence.
        let waiting_outcome_versions = self
            .terminal_archive_waiting
            .values()
            .filter_map(|key| match key {
                ResourceTerminalRecordKeyV1::Outcome(id) => self.outcomes.get(id),
                _ => None,
            })
            .flat_map(|outcome| outcome.exact_evidence.iter());
        let participant_versions = participants
            .grants
            .iter()
            .filter(|(_, participant)| {
                matches!(
                    participant.grant.state,
                    crate::CompletionGrantStateV1::Held
                        | crate::CompletionGrantStateV1::Prepared
                        | crate::CompletionGrantStateV1::Consumed
                )
            })
            .chain(
                participants
                    .terminal_grants
                    .iter()
                    .filter(|(id, _)| !hot_participants.contains(id)),
            )
            .flat_map(|(_, participant)| {
                std::iter::once(&participant.coordinator_source)
                    .chain(external_record_versions(&participant.grant.target_versions))
            });
        let head_versions = self
            .observation_heads
            .values()
            .flat_map(|head| head.source_versions.iter());
        identity_declaration(
            lease_versions
                .chain(participant_versions)
                .chain(waiting_outcome_versions)
                .chain(head_versions),
        )
    }

    #[must_use]
    pub fn computed_continuation(&self) -> PayloadRequiredEvidenceContinuationV1 {
        let dependencies = self
            .transfers
            .values()
            .filter(|transfer| {
                !matches!(
                    transfer.state,
                    ResourceTransferState::Accepted
                        | ResourceTransferState::Lost
                        | ResourceTransferState::ExternalOutflowSettled
                        | ResourceTransferState::Cancelled
                        | ResourceTransferState::Returned
                )
            })
            .flat_map(|transfer| {
                transfer
                    .exact_evidence
                    .iter()
                    .chain(transfer.link_history.iter().map(|link| &link.evidence))
                    .cloned()
            })
            .chain(
                self.completion_leases
                    .acquisitions
                    .values()
                    .filter(|acquisition| {
                        !matches!(
                            acquisition.state,
                            crate::CompletionLeaseAcquisitionStateV1::Released
                                | crate::CompletionLeaseAcquisitionStateV1::Expired
                        )
                    })
                    .flat_map(|acquisition| {
                        acquisition
                            .eligibility_envelope
                            .exact_evidence
                            .iter()
                            .chain(&acquisition.eligibility_envelope.capability_bindings)
                            .chain(&acquisition.eligibility_envelope.route_evidence)
                            .cloned()
                    }),
            )
            // An initial-scenario version stays readable after any seal, so
            // it needs no declaration, and the engine refuses one.
            .filter(|version| {
                !matches!(
                    version.established_by,
                    canwu_api::DomainRecordVersionSource::InitialScenario
                )
            })
            .map(EvidenceRef::DomainRecordVersion)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if dependencies.is_empty() {
            PayloadRequiredEvidenceContinuationV1::completed()
        } else {
            PayloadRequiredEvidenceContinuationV1::active(dependencies)
        }
    }
}

/// The external record versions among `targets`.
fn external_record_versions(
    targets: &[CompletionLockedTargetV1],
) -> impl Iterator<Item = &DomainRecordVersionRef> {
    targets.iter().filter_map(|target| match target {
        CompletionLockedTargetV1::ExternalRecord { version } => Some(version),
        _ => None,
    })
}

/// An identity-only declaration of `versions`: sorted, without duplicates,
/// and without an initial-scenario version, which stays readable after any
/// seal and which the engine refuses as a declaration.
pub(crate) fn identity_declaration<'a>(
    versions: impl IntoIterator<Item = &'a DomainRecordVersionRef>,
) -> IdentityEvidenceDependenciesV1 {
    IdentityEvidenceDependenciesV1::new(
        versions
            .into_iter()
            .filter(|version| {
                !matches!(
                    version.established_by,
                    canwu_api::DomainRecordVersionSource::InitialScenario
                )
            })
            .cloned()
            .map(EvidenceRef::DomainRecordVersion)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResourceError {
    InvalidIdentifier(String),
    InvalidRevision,
    InvalidDefinition(String),
    NotFound(String),
    VersionConflict(String),
    Authority(String),
    Conservation(String),
    Capacity(String),
    LimitExceeded(String),
    MinimumUseful(String),
    ProtectedFloor(String),
    InvalidLifecycle(String),
    IdempotencyConflict(String),
    Overflow,
    /// The record or archive object is behind the archive horizon: swept, or
    /// never kept past the cut (G-140). A host maps it to
    /// [`canwu_api::ErrorCode::ArchiveBehindHorizon`].
    ArchiveBehindHorizon(String),
}

impl ResourceError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidIdentifier(_) => "invalid_identifier",
            Self::InvalidRevision => "invalid_revision",
            Self::InvalidDefinition(_) => "invalid_definition",
            Self::NotFound(_) => "not_found",
            Self::VersionConflict(_) => "version_conflict",
            Self::Authority(_) => "invalid_authority",
            Self::Conservation(_) => "conservation_violation",
            Self::Capacity(_) => "capacity_exceeded",
            Self::LimitExceeded(_) => "limit_exceeded",
            Self::MinimumUseful(_) => "minimum_useful_not_met",
            Self::ProtectedFloor(_) => "protected_floor",
            Self::InvalidLifecycle(_) => "invalid_lifecycle",
            Self::IdempotencyConflict(_) => "idempotency_conflict",
            Self::Overflow => "numeric_overflow",
            Self::ArchiveBehindHorizon(_) => "archive_behind_horizon",
        }
    }
}

impl Display for ResourceError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRevision => formatter.write_str("resource revision must be non-zero"),
            Self::Overflow => formatter.write_str("resource arithmetic overflowed"),
            Self::InvalidIdentifier(message)
            | Self::InvalidDefinition(message)
            | Self::NotFound(message)
            | Self::VersionConflict(message)
            | Self::Authority(message)
            | Self::Conservation(message)
            | Self::Capacity(message)
            | Self::LimitExceeded(message)
            | Self::MinimumUseful(message)
            | Self::ProtectedFloor(message)
            | Self::InvalidLifecycle(message)
            | Self::IdempotencyConflict(message)
            | Self::ArchiveBehindHorizon(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ResourceError {}

pub fn canonical_digest<T: Serialize>(domain: &str, value: &T) -> Result<String, ResourceError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| ResourceError::InvalidDefinition(error.to_string()))?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain.as_bytes());
    hasher.update(&[0]);
    hasher.update(&bytes);
    Ok(hasher.finalize().to_hex().to_string())
}

/// Whether a holder of this kind can ever hold knowledge: a person, an army,
/// a government, or a domain entity, as the engine's publication rule admits
/// ([`canwu_api::SimulationView::knowledge_holder_accepts_publication`]). A
/// core organization, resource, route, or territory, and a person given as
/// an entity, never can. Whether one of the admitted kinds can now is for the
/// view to answer.
#[must_use]
pub fn holder_kind_can_hold_knowledge(holder: &KnowledgeHolderRef) -> bool {
    matches!(
        holder,
        KnowledgeHolderRef::Person(_)
            | KnowledgeHolderRef::Entity(
                EntityRef::Army(_) | EntityRef::Government(_) | EntityRef::Domain(_)
            )
    )
}

pub(crate) fn holder_entity(holder: &KnowledgeHolderRef) -> EntityRef {
    match holder {
        KnowledgeHolderRef::Person(person) => EntityRef::Person(*person),
        KnowledgeHolderRef::Entity(entity) => entity.clone(),
    }
}

#[allow(clippy::needless_pass_by_value)]
pub(crate) fn resource_canwu_error(error: ResourceError) -> canwu_api::CanwuError {
    if let ResourceError::ArchiveBehindHorizon(message) = error {
        return canwu_api::CanwuError::new(canwu_api::ErrorCode::ArchiveBehindHorizon, message);
    }
    canwu_api::CanwuError::new(canwu_api::ErrorCode::InvalidDomainRecord, error.to_string())
}
