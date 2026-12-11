use super::{
    ArmyId, BoundaryIngressGeneration, BoundaryReceipt, BoundaryRequest, CanwuError, CauseRef,
    CommandAttemptId, CommandId, CommandPolicyContext, CommandRequestId,
    CommandTransactionCheckpoint, Deserialize, EntityRef, ErrorCode, EventId, IngressId,
    IngressTransactionCheckpoint, InteractionPolicy, LetterId, PayloadSchema, PersonId,
    RejectionTransactionCheckpoint, Serialize, SimDuration, SimTime, Simulation, SystemCadence,
    TerritoryId, Value, canonical_hash, claim_counter, invalid_snapshot_error,
    is_expected_command_rejection, resolve_command_authority, runtime_entity_exists,
    runtime_entity_identity_exists, runtime_has_unqueued_command_history,
    validate_command_ingress_policy, validate_runtime_cause,
};
use std::cmp::Reverse;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum Issuer {
    Actor(PersonId),
    Human(String),
    Ai(String),
    Institution(String),
    Replay(String),
    Experiment(String),
    Debug,
    System(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandIngress {
    LegacyDirect,
    LiveRequest,
    FrozenReplay,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecisionOrigin {
    Actor {
        actor: PersonId,
    },
    Institution {
        institution: EntityRef,
        responsible_actor: Option<PersonId>,
    },
    Council {
        council_id: String,
    },
    NoResponsibleActor {
        reason: String,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CommandAuthority {
    pub decision_origin: DecisionOrigin,
    pub seat_id: Option<String>,
    pub permission_profile_id: Option<String>,
    pub command_subject: Option<EntityRef>,
}

impl CommandAuthority {
    #[must_use]
    pub const fn for_actor(actor: PersonId) -> Self {
        Self {
            decision_origin: DecisionOrigin::Actor { actor },
            seat_id: None,
            permission_profile_id: None,
            command_subject: None,
        }
    }

    #[must_use]
    pub fn no_responsible_actor(reason: impl Into<String>) -> Self {
        Self {
            decision_origin: DecisionOrigin::NoResponsibleActor {
                reason: reason.into(),
            },
            seat_id: None,
            permission_profile_id: None,
            command_subject: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CommandContext {
    pub issuer: Issuer,
    pub authority: CommandAuthority,
    /// Present only when the engine admitted this command as the selected
    /// action of a validated `DecisionTicket` controller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_controller_id: Option<String>,
    pub run_policy: CommandPolicyContext,
    pub ingress: CommandIngress,
    pub attempt_id: Option<CommandAttemptId>,
    pub command_id: CommandId,
    pub request_id: Option<CommandRequestId>,
    pub revision: u64,
    pub simulation_time: SimTime,
    pub expected_revision: Option<u64>,
    pub expected_time: Option<SimTime>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    OrderMovement {
        subject: EntityRef,
        destination: TerritoryId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cargo: Vec<LetterId>,
    },
    DebugSetArmyMorale {
        army: ArmyId,
        morale: u16,
    },
    Plugin {
        plugin: String,
        command: String,
        payload: Value,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CommandEnvelope {
    pub issuer: Issuer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authority: Option<CommandAuthority>,
    pub command: Command,
    pub expected_time: Option<SimTime>,
}

impl CommandEnvelope {
    #[must_use]
    pub const fn new(issuer: Issuer, command: Command) -> Self {
        Self {
            issuer,
            authority: None,
            command,
            expected_time: None,
        }
    }

    #[must_use]
    pub const fn at_time(mut self, expected_time: SimTime) -> Self {
        self.expected_time = Some(expected_time);
        self
    }

    #[must_use]
    pub fn with_authority(mut self, authority: CommandAuthority) -> Self {
        self.authority = Some(authority);
        self
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CommandRequest {
    pub request_id: CommandRequestId,
    /// Must equal the persisted authoritative revision at command admission.
    ///
    /// Accepted commands, persisted expected rejections, and completed
    /// settlement boundaries advance the revision. Bare clock movement does
    /// not, so declared external commands also carry `envelope.expected_time`.
    pub expected_revision: u64,
    pub envelope: CommandEnvelope,
}

impl CommandRequest {
    #[must_use]
    pub const fn new(
        request_id: CommandRequestId,
        expected_revision: u64,
        envelope: CommandEnvelope,
    ) -> Self {
        Self {
            request_id,
            expected_revision,
            envelope,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CommandAdmission {
    pub(super) request_id: Option<CommandRequestId>,
    pub(super) expected_revision: Option<u64>,
    pub(super) expected_time: Option<SimTime>,
    pub(super) revision_before: u64,
    pub(super) ingress: CommandIngress,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CommandRecord {
    pub id: CommandId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<CommandAttemptId>,
    pub accepted_at: SimTime,
    pub envelope: CommandEnvelope,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emitted_events: Vec<EventId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CommandReceipt {
    pub attempt_id: Option<CommandAttemptId>,
    pub command_id: CommandId,
    pub request_id: Option<CommandRequestId>,
    /// Authoritative revision after the accepted command commits.
    pub revision: u64,
    pub accepted_at: SimTime,
    pub emitted_events: Vec<EventId>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CommandRejection {
    pub attempt_id: Option<CommandAttemptId>,
    pub request_id: Option<CommandRequestId>,
    /// Authoritative revision after persisted rejection evidence commits.
    /// Non-persisted conflicts retain the already committed current revision.
    pub retained_revision: u64,
    pub rejected_at: SimTime,
    pub error: CanwuError,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum CommandOutcome {
    Accepted { receipt: CommandReceipt },
    Rejected { rejection: CommandRejection },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum CommandAttemptOutcome {
    Accepted { command_id: CommandId },
    Rejected { error: CanwuError },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CommandAttemptRecord {
    pub id: CommandAttemptId,
    pub at: SimTime,
    /// Authoritative revision immediately before this attempt transaction.
    pub revision_before: u64,
    pub ingress: CommandIngress,
    pub request_id: Option<CommandRequestId>,
    pub expected_revision: Option<u64>,
    pub envelope: CommandEnvelope,
    pub outcome: CommandAttemptOutcome,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IngressClass {
    Command,
    Communication,
    Acknowledgement,
    Information,
    Decision,
    ScheduledSystem,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PluginIngressDescriptor {
    pub name: String,
    pub description: String,
    pub class: IngressClass,
    pub payload_schema: PayloadSchema,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PluginIngressRequest {
    pub plugin: String,
    pub packet_type: String,
    pub due_at: SimTime,
    pub priority: i32,
    pub payload: Value,
    pub affected_entities: Vec<EntityRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CauseRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive_retention: Vec<PluginArchiveRetention>,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginArchiveRetention {
    pub namespace: String,
    pub object_id: String,
}

/// Opaque capability issued only while a plugin registers a kernel-internal
/// ingress type. Hosts can pass the capability back but cannot construct or
/// alter it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginIngressPermit {
    pub(super) plugin: String,
    pub(super) packet_type: String,
    pub(super) semantic_hash: String,
    pub(super) token: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "maintenance", rename_all = "snake_case")]
pub enum MaintenanceIngressRequest {
    DecisionArchive {
        commit: super::VerifiedDecisionArchiveCommit,
    },
    OwnerAuthorized {
        commit: super::VerifiedOwnerAuthorizedMaintenanceCommit,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaintenanceDisposition {
    Applied,
    RejectedStale,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceRejectionReceipt {
    pub token: String,
    pub expected_source_root: String,
    pub observed_source_root: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceChangeRecord {
    pub kind: String,
    pub token: String,
    pub disposition: MaintenanceDisposition,
    pub source_root: String,
    pub target_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection: Option<MaintenanceRejectionReceipt>,
}

impl PluginIngressRequest {
    #[must_use]
    pub fn new(
        plugin: impl Into<String>,
        packet_type: impl Into<String>,
        due_at: SimTime,
        payload: Value,
    ) -> Self {
        Self {
            plugin: plugin.into(),
            packet_type: packet_type.into(),
            due_at,
            priority: 0,
            payload,
            affected_entities: Vec::new(),
            cause: None,
            archive_retention: Vec::new(),
        }
    }

    #[must_use]
    pub const fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    #[must_use]
    pub fn with_entity(mut self, entity: EntityRef) -> Self {
        self.affected_entities.push(entity);
        self
    }

    #[must_use]
    pub fn caused_by(mut self, cause: CauseRef) -> Self {
        self.cause = Some(cause);
        self
    }

    #[must_use]
    pub fn with_archive_retention(
        mut self,
        retention: impl IntoIterator<Item = PluginArchiveRetention>,
    ) -> Self {
        self.archive_retention.extend(retention);
        self
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IngressPayload {
    Command {
        request: Box<CommandRequest>,
    },
    Plugin {
        plugin: String,
        packet_type: String,
        payload: Value,
        affected_entities: Vec<EntityRef>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        archive_retention: Vec<PluginArchiveRetention>,
    },
    Calendar {
        cadences: Vec<SystemCadence>,
        /// Host calendar marks, in canonical order; each mark's cadence is
        /// among `cadences`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        calendar_marks: Vec<super::CalendarMark>,
    },
    Decision {
        request: Box<super::DecisionIngressRequest>,
    },
    Maintenance {
        request: Box<MaintenanceIngressRequest>,
    },
    /// A host rebinding of the run's seat to another existing person, queued
    /// by [`Simulation::rebind_seat`] and decided at the start of the
    /// boundary that admits it.
    SeatRebinding {
        request: Box<super::SeatRebindingRequest>,
    },
    /// Terminal withdrawal of one still-pending plugin ingress item, recorded
    /// strictly before that item's due time.
    ///
    /// The record is never queued or admitted itself: it takes effect when it
    /// is appended, its `due_at` equals its `issued_at`, and the withdrawn
    /// item never reaches a boundary. Nothing is rolled back; the withdrawn
    /// record stays in the journal as evidence.
    PluginCancellation {
        /// The withdrawn plugin ingress item.
        cancelled: IngressId,
        authority: IngressCancellationAuthority,
        reason: String,
    },
}

/// Authority that withdrew a queued plugin ingress item.
///
/// Only the issuer of an item may withdraw it: the trusted host for items it
/// enqueued through the ordinary host API, the owning plugin's opaque
/// registration permit for its internal packet types, or a boundary system of
/// the plugin that scheduled the item inside the engine.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IngressCancellationAuthority {
    /// Host withdrawal of a host-enqueued item whose packet type any host may
    /// enqueue without a permit.
    Host,
    /// Withdrawal through the owning plugin's [`PluginIngressPermit`] for the
    /// item's exact internal packet type. Covers host-enqueued items of that
    /// type and items the same plugin scheduled inside the engine.
    PluginPermit,
    /// Withdrawal by a boundary system of the plugin that scheduled the item
    /// inside the engine, through [`super::BoundaryDirective::CancelPluginIngress`].
    BoundarySystem,
}

/// Maximum UTF-8 byte length of a plugin ingress cancellation reason.
pub const MAX_INGRESS_CANCELLATION_REASON_BYTES: usize = 1_024;

pub(super) fn valid_ingress_cancellation_reason(reason: &str) -> bool {
    !reason.is_empty()
        && reason == reason.trim()
        && reason.len() <= MAX_INGRESS_CANCELLATION_REASON_BYTES
}

/// Evidence presented with one cancellation request.
#[derive(Clone, Copy)]
pub(super) struct PluginIngressCancellationProof<'a> {
    /// Opaque permit presented by a live host call.
    pub(super) permit: Option<&'a PluginIngressPermit>,
    /// Exact replay reproduces a recorded permit withdrawal without the token.
    pub(super) replay: bool,
    /// Plugin whose boundary system proposed the cancellation directive.
    pub(super) boundary_plugin: Option<&'a str>,
    /// Generation evidence staged earlier in the current boundary.
    pub(super) current_generations: &'a [BoundaryIngressGeneration],
}

/// Who issued a queued plugin ingress item, as far as cancellation authority
/// is concerned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PluginIngressIssuer<'a> {
    /// Enqueued by the trusted host (with or without a permit).
    Host,
    /// Scheduled inside the engine by this plugin's boundary system or command.
    Plugin(&'a str),
}

/// Checks the issuer-only authority rule shared by live cancellation and
/// snapshot validation. The caller has already proved any permit token.
pub(super) fn plugin_ingress_cancellation_authorized(
    authority: IngressCancellationAuthority,
    issuer: PluginIngressIssuer<'_>,
    target_plugin: &str,
    internal: bool,
    boundary_plugin: Option<&str>,
) -> bool {
    match authority {
        IngressCancellationAuthority::Host => issuer == PluginIngressIssuer::Host && !internal,
        IngressCancellationAuthority::PluginPermit => {
            internal
                && match issuer {
                    PluginIngressIssuer::Host => true,
                    PluginIngressIssuer::Plugin(plugin) => plugin == target_plugin,
                }
        }
        IngressCancellationAuthority::BoundarySystem => {
            boundary_plugin.is_some_and(|plugin| issuer == PluginIngressIssuer::Plugin(plugin))
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct IngressRecord {
    pub id: IngressId,
    pub issued_at: SimTime,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub eligible_boundary_count: u64,
    pub due_at: SimTime,
    pub class: IngressClass,
    pub priority: i32,
    pub payload: IngressPayload,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CauseRef>,
}

/// The refusal of command request ID 0, at admission and at enqueue.
pub(super) fn zero_command_request_id_error() -> CanwuError {
    CanwuError::new(
        ErrorCode::InvalidPayload,
        "command request IDs must be nonzero",
    )
}

/// The refusal of a request whose ID a retired command request used.
pub(super) fn retired_request_error(request_id: CommandRequestId) -> CanwuError {
    CanwuError::new(
        ErrorCode::RequestOutcomeRetired,
        format!(
            "command request {request_id} settled before the run's request outcome retention: its outcome is no longer kept, its ID stays used, and a new request needs a new ID"
        ),
    )
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct IngressReceipt {
    pub ingress_id: IngressId,
    pub issued_at: SimTime,
    pub due_at: SimTime,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct IngressQueueKey {
    pub due_at: SimTime,
    pub class: IngressClass,
    pub priority: Reverse<i32>,
    pub issued_at: SimTime,
    pub id: IngressId,
}

impl IngressQueueKey {
    #[must_use]
    pub(crate) const fn from_record(record: &IngressRecord) -> Self {
        Self {
            due_at: record.due_at,
            class: record.class,
            priority: Reverse(record.priority),
            issued_at: record.issued_at,
            id: record.id,
        }
    }
}

impl Simulation {
    pub fn submit(&mut self, envelope: CommandEnvelope) -> Result<CommandReceipt, CanwuError> {
        match self.admit_command(
            None,
            None,
            envelope,
            CommandIngress::LegacyDirect,
            None,
            false,
        )? {
            CommandOutcome::Accepted { receipt } => Ok(receipt),
            CommandOutcome::Rejected { rejection } => Err(rejection.error),
        }
    }

    pub fn enqueue_command(
        &mut self,
        due_at: SimTime,
        priority: i32,
        request: CommandRequest,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_canonical_ingress_can_start()?;
        self.ensure_command_ingress_family(CommandIngress::LiveRequest)?;
        // Admission refuses ID 0 and a save refuses a queued command that
        // carries it, so it is refused here, before anything is queued.
        if request.request_id.get() == 0 {
            return Err(zero_command_request_id_error());
        }
        if self.command_request_retired(request.request_id) {
            return Err(retired_request_error(request.request_id));
        }
        if let Some(existing) = self
            .state
            .evidence
            .archived_ingress_requests
            .get(&request.request_id)
        {
            let input_hash = canonical_hash(
                "canwu.archive.ingress.command.v1",
                &(due_at, priority, &request),
            )?;
            if existing.input_hash == input_hash {
                return Ok(existing.receipt.clone());
            }
            return Err(CanwuError::new(
                ErrorCode::IdempotencyConflict,
                format!(
                    "command request {} is already queued with different ingress content",
                    request.request_id
                ),
            ));
        }
        for record in self.state.evidence.ingress_records() {
            let IngressPayload::Command { request: existing } = &record.payload else {
                continue;
            };
            if existing.request_id != request.request_id {
                continue;
            }
            if existing.as_ref() == &request
                && record.due_at == due_at
                && record.priority == priority
            {
                return Ok(IngressReceipt {
                    ingress_id: record.id,
                    issued_at: record.issued_at,
                    due_at: record.due_at,
                });
            }
            return Err(CanwuError::new(
                ErrorCode::IdempotencyConflict,
                format!(
                    "command request {} is already queued with different ingress content",
                    request.request_id
                ),
            ));
        }
        if self.command_request_id_is_in_use(request.request_id) {
            return Err(CanwuError::new(
                ErrorCode::IdempotencyConflict,
                format!(
                    "command request {} is already reserved or processed",
                    request.request_id
                ),
            ));
        }
        if request
            .envelope
            .expected_time
            .is_some_and(|expected| expected != due_at)
        {
            return Err(CanwuError::new(
                ErrorCode::SimulationTimeConflict,
                "queued command expected time must equal its due simulation time",
            ));
        }
        self.append_ingress(
            due_at,
            IngressClass::Command,
            priority,
            IngressPayload::Command {
                request: Box::new(request),
            },
            None,
            false,
        )
    }

    pub fn enqueue_plugin_ingress(
        &mut self,
        request: PluginIngressRequest,
    ) -> Result<IngressReceipt, CanwuError> {
        self.enqueue_plugin_ingress_inner(request, None, false)
    }

    /// Queues a plugin-owned internal ingress through an opaque capability
    /// returned by [`super::plugins::PluginRegistrar::register_internal_ingress`].
    pub fn enqueue_permitted_plugin_ingress(
        &mut self,
        request: PluginIngressRequest,
        permit: &PluginIngressPermit,
    ) -> Result<IngressReceipt, CanwuError> {
        self.enqueue_plugin_ingress_inner(request, Some(permit), false)
    }

    pub(super) fn replay_plugin_ingress(
        &mut self,
        request: PluginIngressRequest,
    ) -> Result<IngressReceipt, CanwuError> {
        self.enqueue_plugin_ingress_inner(request, None, true)
    }

    /// Withdraws a pending plugin ingress item that the host enqueued through
    /// [`Self::enqueue_plugin_ingress`].
    ///
    /// The item must still be queued and strictly before its due time;
    /// otherwise (including archived IDs) the call fails with
    /// [`ErrorCode::LateIngress`]. Items of internal packet types require
    /// [`Self::cancel_permitted_plugin_ingress`], and items scheduled inside
    /// the engine can be withdrawn only by their issuing plugin; both fail
    /// here with [`ErrorCode::InvalidAuthority`]. Unknown IDs fail with
    /// [`ErrorCode::EvidenceUnavailable`]; non-plugin targets and reasons
    /// that are empty, untrimmed, or longer than
    /// [`MAX_INGRESS_CANCELLATION_REASON_BYTES`] fail with
    /// [`ErrorCode::InvalidPayload`]; declared read-only runs fail with
    /// [`ErrorCode::InteractionReadOnly`].
    ///
    /// The withdrawal is appended to the ingress journal as a terminal
    /// [`IngressPayload::PluginCancellation`] record; the returned receipt
    /// names that record. The withdrawn item is never admitted and never
    /// settles, and nothing is rolled back.
    pub fn cancel_plugin_ingress(
        &mut self,
        ingress_id: IngressId,
        reason: impl Into<String>,
    ) -> Result<IngressReceipt, CanwuError> {
        self.cancel_plugin_ingress_inner(
            ingress_id,
            IngressCancellationAuthority::Host,
            None,
            reason.into(),
            false,
        )
    }

    /// Withdraws a pending plugin ingress item of an internal packet type
    /// through the owning plugin's opaque registration permit.
    ///
    /// The permit must match the item's exact plugin and packet type. It
    /// covers host-enqueued items of that type and items the same plugin
    /// scheduled inside the engine, but not items another plugin scheduled
    /// into this packet type. Timing and journal rules match
    /// [`Self::cancel_plugin_ingress`].
    pub fn cancel_permitted_plugin_ingress(
        &mut self,
        ingress_id: IngressId,
        permit: &PluginIngressPermit,
        reason: impl Into<String>,
    ) -> Result<IngressReceipt, CanwuError> {
        self.cancel_plugin_ingress_inner(
            ingress_id,
            IngressCancellationAuthority::PluginPermit,
            Some(permit),
            reason.into(),
            false,
        )
    }

    pub(super) fn replay_plugin_ingress_cancellation(
        &mut self,
        ingress_id: IngressId,
        authority: IngressCancellationAuthority,
        reason: String,
    ) -> Result<IngressReceipt, CanwuError> {
        if authority == IngressCancellationAuthority::BoundarySystem {
            return Err(CanwuError::new(
                ErrorCode::ReplayMismatch,
                "boundary-system ingress cancellation must be reproduced by its boundary",
            ));
        }
        self.cancel_plugin_ingress_inner(ingress_id, authority, None, reason, true)
    }

    fn cancel_plugin_ingress_inner(
        &mut self,
        ingress_id: IngressId,
        authority: IngressCancellationAuthority,
        permit: Option<&PluginIngressPermit>,
        reason: String,
        replay: bool,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_canonical_ingress_can_start()?;
        if !replay
            && self
                .state
                .metadata
                .run_configuration
                .declared()
                .is_some_and(|configuration| {
                    configuration.interaction == InteractionPolicy::ReadOnly
                })
        {
            return Err(CanwuError::new(
                ErrorCode::InteractionReadOnly,
                "the run interaction policy rejects newly authored plugin ingress cancellation",
            ));
        }
        let target = self.plugin_ingress_cancellation_target(
            ingress_id,
            authority,
            PluginIngressCancellationProof {
                permit,
                replay,
                boundary_plugin: None,
                current_generations: &[],
            },
            &reason,
        )?;
        self.append_plugin_ingress_cancellation(target, authority, reason, None)
    }

    /// Resolves and authorizes one cancellation target, returning its exact
    /// pending queue entry.
    pub(super) fn plugin_ingress_cancellation_target(
        &self,
        ingress_id: IngressId,
        authority: IngressCancellationAuthority,
        proof: PluginIngressCancellationProof<'_>,
        reason: &str,
    ) -> Result<IngressQueueKey, CanwuError> {
        if !valid_ingress_cancellation_reason(reason) {
            return Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                format!(
                    "plugin ingress cancellation reason must be nonempty trimmed text of at most {MAX_INGRESS_CANCELLATION_REASON_BYTES} bytes"
                ),
            ));
        }
        let Some(record) = self.state.evidence.ingress_record(ingress_id) else {
            if ingress_id.get() != 0
                && ingress_id.get() <= self.state.evidence.archived.ingress_count
            {
                return Err(CanwuError::new(
                    ErrorCode::LateIngress,
                    format!("ingress {ingress_id} is archived and no longer pending"),
                ));
            }
            return Err(CanwuError::new(
                ErrorCode::EvidenceUnavailable,
                format!("ingress {ingress_id} does not exist"),
            ));
        };
        let IngressPayload::Plugin {
            plugin,
            packet_type,
            ..
        } = &record.payload
        else {
            return Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                format!("ingress {ingress_id} is not plugin ingress and cannot be cancelled"),
            ));
        };
        let internal = self
            .plugins
            .internal_ingress
            .contains(&(plugin.clone(), packet_type.clone()));
        if authority == IngressCancellationAuthority::PluginPermit && !proof.replay {
            let permitted = match proof.permit {
                Some(permit) => self.plugin_ingress_permit_matches(plugin, packet_type, permit)?,
                None => false,
            };
            if !permitted {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "plugin ingress cancellation requires the item's exact opaque registration permit",
                ));
            }
        }
        let issuer = self.plugin_ingress_issuer(record, plugin, proof.current_generations)?;
        if !plugin_ingress_cancellation_authorized(
            authority,
            issuer,
            plugin,
            internal,
            proof.boundary_plugin,
        ) {
            return Err(CanwuError::new(
                ErrorCode::InvalidAuthority,
                format!("only the issuer of ingress {ingress_id} may cancel it"),
            ));
        }
        let key = IngressQueueKey::from_record(record);
        if !self.state.scheduler.pending_ingress.contains(&key)
            || record.due_at <= self.state.scheduler.now
        {
            return Err(CanwuError::new(
                ErrorCode::LateIngress,
                format!(
                    "ingress {ingress_id} is already due, admitted, or cancelled at {}",
                    self.state.scheduler.now
                ),
            ));
        }
        Ok(key)
    }

    /// Returns who issued a retained plugin ingress record.
    pub(super) fn plugin_ingress_issuer<'a>(
        &'a self,
        record: &IngressRecord,
        plugin: &'a str,
        current_generations: &'a [BoundaryIngressGeneration],
    ) -> Result<PluginIngressIssuer<'a>, CanwuError> {
        if let Some(CauseRef::Boundary(boundary)) = &record.cause
            && self.state.evidence.retained_boundary(*boundary).is_none()
            && let Some(generation) = self.state.evidence.pinned.generation(record.id)
        {
            // A sealed producing boundary: the kept provenance fact names the
            // plugin that scheduled the packet.
            return Ok(PluginIngressIssuer::Plugin(generation.issuer.as_str()));
        }
        match &record.cause {
            None | Some(CauseRef::System(_)) => Ok(PluginIngressIssuer::Host),
            Some(CauseRef::Command(_)) => Ok(PluginIngressIssuer::Plugin(plugin)),
            Some(CauseRef::Boundary(boundary)) => self
                .state
                .evidence
                .retained_boundary(*boundary)
                .map_or(current_generations, |boundary| {
                    boundary.generated_ingress.as_slice()
                })
                .iter()
                .find(|generation| generation.ingress == record.id)
                .map(|generation| PluginIngressIssuer::Plugin(generation.plugin.as_str()))
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidSnapshot,
                        "boundary-generated ingress lacks its generation evidence",
                    )
                }),
            Some(CauseRef::Event(_)) => Err(CanwuError::new(
                ErrorCode::InvalidAuthority,
                "event-caused ingress has no cancellable issuer",
            )),
        }
    }

    fn plugin_ingress_permit_matches(
        &self,
        plugin: &str,
        packet_type: &str,
        permit: &PluginIngressPermit,
    ) -> Result<bool, CanwuError> {
        let semantic_hash = self
            .plugins
            .descriptors
            .get(plugin)
            .map(|descriptor| descriptor.semantic_hash.as_str())
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::PluginNotActive,
                    "internal plugin ingress owner is unavailable",
                )
            })?;
        let expected_token = super::canonical_hash(
            "canwu.plugin.internal-ingress-permit.v1",
            &(plugin, packet_type, semantic_hash),
        )?;
        Ok(permit.plugin == plugin
            && permit.packet_type == packet_type
            && permit.semantic_hash == semantic_hash
            && permit.token == expected_token)
    }

    /// Appends one terminal cancellation record and removes its target from
    /// the canonical queue in the same transaction.
    pub(super) fn append_plugin_ingress_cancellation(
        &mut self,
        target: IngressQueueKey,
        authority: IngressCancellationAuthority,
        reason: String,
        cause: Option<CauseRef>,
    ) -> Result<IngressReceipt, CanwuError> {
        let transaction = IngressTransactionCheckpoint::capture(&self.state);
        let receipt =
            self.push_plugin_ingress_cancellation(target, authority, reason, cause, false)?;
        if let Err(error) = self.refresh_checkpoint_hash() {
            transaction.restore_cancellation(&mut self.state, target);
            return Err(error);
        }
        Ok(receipt)
    }

    /// Appends the cancellation record of a boundary system's
    /// `CancelPluginIngress` while its boundary settles. The record and its
    /// queue effects are those of [`Self::append_plugin_ingress_cancellation`];
    /// the checkpoint hash is left to the boundary, as
    /// [`Self::append_boundary_ingress`] explains.
    pub(super) fn append_boundary_ingress_cancellation(
        &mut self,
        target: IngressQueueKey,
        authority: IngressCancellationAuthority,
        reason: String,
        cause: Option<CauseRef>,
    ) -> Result<IngressReceipt, CanwuError> {
        self.push_plugin_ingress_cancellation(target, authority, reason, cause, true)
    }

    /// Claims the cancellation record's identity and applies it to the
    /// journal and the queue, leaving the checkpoint hash to the caller. It
    /// fails only before it changes anything.
    fn push_plugin_ingress_cancellation(
        &mut self,
        target: IngressQueueKey,
        authority: IngressCancellationAuthority,
        reason: String,
        cause: Option<CauseRef>,
        after_current_boundary: bool,
    ) -> Result<IngressReceipt, CanwuError> {
        let (id, next_id, eligible_boundary_count) =
            self.next_ingress_identity(after_current_boundary)?;
        let now = self.state.scheduler.now;
        let record = IngressRecord {
            id: IngressId::new(id),
            issued_at: now,
            eligible_boundary_count,
            due_at: now,
            class: target.class,
            priority: 0,
            payload: IngressPayload::PluginCancellation {
                cancelled: target.id,
                authority,
                reason,
            },
            cause,
        };
        self.state.counters.next_ingress_id = next_id;
        self.state.scheduler.pending_ingress.remove(&target);
        self.state.scheduler.cancelled_ingress.insert(target.id);
        self.state
            .evidence
            .pinned
            .set_ingress_status(target.id, super::PluginIngressStatus::Cancelled);
        self.state.evidence.push_ingress(record);
        self.state.metadata.plugin_registration_closed = true;
        Ok(IngressReceipt {
            ingress_id: IngressId::new(id),
            issued_at: now,
            due_at: now,
        })
    }

    fn enqueue_plugin_ingress_inner(
        &mut self,
        mut request: PluginIngressRequest,
        permit: Option<&PluginIngressPermit>,
        replay: bool,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_canonical_ingress_can_start()?;
        if !replay
            && self
                .state
                .metadata
                .run_configuration
                .declared()
                .is_some_and(|configuration| {
                    configuration.interaction == InteractionPolicy::ReadOnly
                })
        {
            return Err(CanwuError::new(
                ErrorCode::InteractionReadOnly,
                "the run interaction policy rejects newly authored plugin ingress",
            ));
        }
        let key = (request.plugin.clone(), request.packet_type.clone());
        let descriptor = self.plugins.ingress.get(&key).ok_or_else(|| {
            CanwuError::new(
                ErrorCode::InvalidPayload,
                format!(
                    "plugin ingress type {}.{} is not registered",
                    request.plugin, request.packet_type
                ),
            )
        })?;
        let internal = self.plugins.internal_ingress.contains(&key);
        if internal && !replay {
            let permitted = match permit {
                Some(permit) => self.plugin_ingress_permit_matches(
                    &request.plugin,
                    &request.packet_type,
                    permit,
                )?,
                None => false,
            };
            if !permitted {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "plugin-owned internal ingress requires its opaque registration permit",
                ));
            }
        }
        if !request.archive_retention.is_empty() && !internal && !replay {
            return Err(CanwuError::new(
                ErrorCode::InvalidAuthority,
                "archive retention may be attached only to plugin-owned internal ingress",
            ));
        }
        request.archive_retention.sort();
        request.archive_retention.dedup();
        if request.archive_retention.len() > 32_768
            || request.archive_retention.iter().any(|retention| {
                retention.namespace.is_empty()
                    || retention.namespace.len() > 128
                    || retention.object_id.is_empty()
                    || retention.object_id.len() > 256
                    || !retention.namespace.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || matches!(byte, b'.' | b'-' | b'_')
                    })
                    || !retention.object_id.is_ascii()
            })
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                "plugin ingress archive retention is malformed or exceeds its hard limit",
            ));
        }
        self.plugins.validate_archive_retention(
            &request.plugin,
            &request.packet_type,
            &request.payload,
            &request.archive_retention,
        )?;
        descriptor.payload_schema.validate(&request.payload)?;
        request.affected_entities.sort();
        request.affected_entities.dedup();
        if request
            .affected_entities
            .iter()
            .any(|entity| !runtime_entity_identity_exists(&self.state, entity))
        {
            return Err(CanwuError::new(
                ErrorCode::EntityNotFound,
                "plugin ingress references an unknown entity identity",
            ));
        }
        if let Some(cause) = &request.cause {
            if matches!(
                cause,
                CauseRef::Boundary(_) | CauseRef::Command(_) | CauseRef::Event(_)
            ) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPayload,
                    "boundary, command, and event causes are reserved for plugin-generated ingress",
                ));
            }
            validate_runtime_cause(&self.state, cause)?;
        }
        self.append_ingress(
            request.due_at,
            descriptor.class,
            request.priority,
            IngressPayload::Plugin {
                plugin: request.plugin,
                packet_type: request.packet_type,
                payload: request.payload,
                affected_entities: request.affected_entities,
                archive_retention: request.archive_retention,
            },
            request.cause,
            false,
        )
    }

    pub fn schedule_calendar_boundary(
        &mut self,
        due_at: SimTime,
        cadences: Vec<SystemCadence>,
    ) -> Result<IngressReceipt, CanwuError> {
        self.schedule_calendar_ingress(due_at, cadences, Vec::new())
    }

    /// Queues a calendar boundary that carries host calendar marks: at
    /// `due_at` the boundary has each mark's cadence and each mark, so a
    /// system keyed to a mark's calendar and cadence is due, and so is every
    /// system of that cadence without a calendar key.
    ///
    /// Calendar ingress due at one instant is merged into one boundary,
    /// unmarked cadences from `schedule_calendar_boundary` included.
    ///
    /// # Errors
    ///
    /// `InvalidBoundary` when `marks` is empty, a mark has the
    /// `EventDriven` cadence, or a calendar key is empty, has surrounding
    /// whitespace or a control character, or is longer than
    /// [`super::MAX_CALENDAR_KEY_BYTES`].
    pub fn schedule_calendar_marks(
        &mut self,
        due_at: SimTime,
        marks: Vec<super::CalendarMark>,
    ) -> Result<IngressReceipt, CanwuError> {
        if marks.is_empty() {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "calendar mark ingress requires at least one mark",
            ));
        }
        self.schedule_calendar_ingress(due_at, Vec::new(), marks)
    }

    /// Queues calendar ingress with `cadences` and `marks` in canonical
    /// form: the marks sorted and deduplicated, and the cadences the union of
    /// `cadences` and the marks' cadences, sorted and deduplicated. Exact
    /// replay re-queues a recorded calendar record through it unchanged.
    pub(super) fn schedule_calendar_ingress(
        &mut self,
        due_at: SimTime,
        mut cadences: Vec<SystemCadence>,
        mut calendar_marks: Vec<super::CalendarMark>,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_canonical_ingress_can_start()?;
        calendar_marks.sort();
        calendar_marks.dedup();
        cadences.extend(calendar_marks.iter().map(|mark| mark.cadence.clone()));
        if cadences.contains(&SystemCadence::EventDriven) {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "calendar ingress cannot declare event-driven cadence",
            ));
        }
        cadences.sort();
        cadences.dedup();
        if cadences.is_empty() {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "calendar ingress requires at least one scheduled cadence",
            ));
        }
        if !super::calendar_marks_are_canonical(&cadences, &calendar_marks) {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!(
                    "calendar keys must be non-empty, trimmed labels without control characters of at most {} bytes",
                    super::MAX_CALENDAR_KEY_BYTES
                ),
            ));
        }
        self.append_ingress(
            due_at,
            IngressClass::ScheduledSystem,
            0,
            IngressPayload::Calendar {
                cadences,
                calendar_marks,
            },
            Some(CauseRef::System("canwu.core.calendar".to_owned())),
            false,
        )
    }

    pub(super) fn append_ingress(
        &mut self,
        due_at: SimTime,
        class: IngressClass,
        priority: i32,
        payload: IngressPayload,
        cause: Option<CauseRef>,
        after_current_boundary: bool,
    ) -> Result<IngressReceipt, CanwuError> {
        let transaction = IngressTransactionCheckpoint::capture(&self.state);
        let (receipt, queue_key) = self.push_ingress_record(
            due_at,
            class,
            priority,
            payload,
            cause,
            after_current_boundary,
        )?;
        if let Err(error) = self.refresh_checkpoint_hash() {
            transaction.restore(&mut self.state, &queue_key);
            return Err(error);
        }
        Ok(receipt)
    }

    /// Appends an ingress record that a boundary generates while it settles:
    /// a boundary system's `ScheduleIngress` or `SchedulePluginIngress`, or a
    /// boundary-generated decision. The record, its ID, issue time, due time,
    /// eligibility cut, queue key, and receipt are the ones
    /// [`Self::append_ingress`] gives, claimed at the same point of the
    /// boundary. Only the checkpoint hash is not recomputed here: settlement
    /// recomputes it over the whole state as its last step, nothing reads it
    /// in between (a boundary view does not expose it), and a boundary that
    /// fails after this append restores the state it started from. A refresh
    /// here would hash every commitment root the boundary has dirtied so far,
    /// and the boundary's own hashing phase would hash again every root dirtied
    /// after it.
    pub(super) fn append_boundary_ingress(
        &mut self,
        due_at: SimTime,
        class: IngressClass,
        priority: i32,
        payload: IngressPayload,
        cause: Option<CauseRef>,
    ) -> Result<IngressReceipt, CanwuError> {
        self.push_ingress_record(due_at, class, priority, payload, cause, true)
            .map(|(receipt, _)| receipt)
    }

    /// Claims the record's identity and appends it to the journal and the
    /// queue, leaving the checkpoint hash to the caller. It fails only before
    /// it changes anything.
    fn push_ingress_record(
        &mut self,
        due_at: SimTime,
        class: IngressClass,
        priority: i32,
        payload: IngressPayload,
        cause: Option<CauseRef>,
        after_current_boundary: bool,
    ) -> Result<(IngressReceipt, IngressQueueKey), CanwuError> {
        if due_at < self.state.scheduler.now {
            return Err(CanwuError::new(
                ErrorCode::LateIngress,
                format!(
                    "ingress due at {due_at} cannot be queued after committed time {}",
                    self.state.scheduler.now
                ),
            ));
        }
        let (id, next_id, eligible_boundary_count) =
            self.next_ingress_identity(after_current_boundary)?;
        let record = IngressRecord {
            id: IngressId::new(id),
            issued_at: self.state.scheduler.now,
            eligible_boundary_count,
            due_at,
            class,
            priority,
            payload,
            cause,
        };
        let queue_key = IngressQueueKey::from_record(&record);
        self.state.counters.next_ingress_id = next_id;
        self.state.scheduler.pending_ingress.insert(queue_key);
        let receipt = IngressReceipt {
            ingress_id: record.id,
            issued_at: record.issued_at,
            due_at: record.due_at,
        };
        self.state.evidence.push_ingress(record);
        self.state.metadata.plugin_registration_closed = true;
        Ok((receipt, queue_key))
    }

    /// Claims the next ingress identifier and its journal eligibility cut.
    fn next_ingress_identity(
        &self,
        after_current_boundary: bool,
    ) -> Result<(u64, u64, u64), CanwuError> {
        let (id, next_id) = claim_counter(self.state.counters.next_ingress_id, "ingress ID")?;
        let boundary_count = self
            .state
            .evidence
            .archived
            .boundary_count
            .checked_add(
                u64::try_from(self.state.evidence.boundaries.len()).map_err(|_| {
                    CanwuError::new(
                        ErrorCode::IdentifierExhausted,
                        "boundary count exceeds the ingress journal range",
                    )
                })?,
            )
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::IdentifierExhausted,
                    "boundary count exceeds the ingress journal range",
                )
            })?;
        let eligible_boundary_count = if after_current_boundary {
            boundary_count.checked_add(1).ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::IdentifierExhausted,
                    "ingress boundary eligibility exceeds the journal range",
                )
            })?
        } else {
            boundary_count
        };
        Ok((id, next_id, eligible_boundary_count))
    }

    pub fn process_command(
        &mut self,
        request: CommandRequest,
    ) -> Result<CommandOutcome, CanwuError> {
        self.ensure_runtime_ready()?;
        if self.state.evidence.archived.ingress_count != 0
            || !self.state.evidence.ingress.is_empty()
        {
            return Err(CanwuError::new(
                ErrorCode::MixedCommandIngress,
                "direct command requests cannot bypass an active canonical ingress journal",
            ));
        }
        self.admit_command(
            Some(request.request_id),
            Some(request.expected_revision),
            request.envelope,
            CommandIngress::LiveRequest,
            None,
            true,
        )
    }

    pub(super) fn admit_command(
        &mut self,
        request_id: Option<CommandRequestId>,
        expected_revision: Option<u64>,
        envelope: CommandEnvelope,
        ingress: CommandIngress,
        decision_controller_id: Option<String>,
        record_attempt: bool,
    ) -> Result<CommandOutcome, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_command_ingress_family(ingress)?;
        if let Some(cached) =
            self.cached_command_outcome(request_id, expected_revision, &envelope)?
        {
            return Ok(cached);
        }

        let revision_before = self.revision();
        let admission = CommandAdmission {
            request_id,
            expected_revision,
            expected_time: envelope.expected_time,
            revision_before,
            ingress,
        };
        let attempt_id = if record_attempt {
            let (value, _) = claim_counter(
                self.state.counters.next_command_attempt_id,
                "command attempt ID",
            )?;
            CommandAttemptId::new(value)
        } else {
            CommandAttemptId::default()
        };
        let authority = match resolve_command_authority(&envelope) {
            Ok(authority) => authority,
            Err(error) if is_expected_command_rejection(&error.code) && record_attempt => {
                return self.record_command_rejection(attempt_id, admission, envelope, error);
            }
            Err(error) => return Err(error),
        };
        if let Err(error) = self.validate_command_ingress(&envelope.issuer, &authority, admission) {
            if is_expected_command_rejection(&error.code) && record_attempt {
                return self.record_command_rejection(attempt_id, admission, envelope, error);
            }
            return Err(error);
        }
        if let Some(expected_time) = envelope.expected_time
            && expected_time != self.state.scheduler.now
        {
            let error = CanwuError::new(
                ErrorCode::SimulationTimeConflict,
                format!(
                    "command expected time {expected_time}, but simulation is at {}",
                    self.state.scheduler.now
                ),
            );
            if record_attempt {
                return self.record_command_rejection(attempt_id, admission, envelope, error);
            }
            return Err(error);
        }
        if let Err(error) = self.validate_command_issuer(&envelope.issuer, &authority) {
            if record_attempt {
                return self.record_command_rejection(attempt_id, admission, envelope, error);
            }
            return Err(error);
        }

        let (command_id_value, next_command_id) =
            claim_counter(self.state.counters.next_command_id, "command ID")?;
        let (correlation_id, next_correlation_id) =
            claim_counter(self.state.counters.next_correlation_id, "correlation ID")?;
        let command_id = CommandId::new(command_id_value);
        let context = CommandContext {
            issuer: envelope.issuer.clone(),
            authority,
            decision_controller_id,
            run_policy: self.state.metadata.run_configuration.command_policy(),
            ingress: admission.ingress,
            attempt_id: record_attempt.then_some(attempt_id),
            command_id,
            request_id: admission.request_id,
            revision: admission.revision_before,
            simulation_time: self.state.scheduler.now,
            expected_revision: admission.expected_revision,
            expected_time: envelope.expected_time,
        };
        // `prepare_command` borrows the runtime immutably, so the recorder of
        // a profiled boundary is lent to it for the call.
        let mut recorder = self.boundary_profiler.lend_recorder();
        let prepared = self.prepare_command(&envelope, &context, recorder.as_mut());
        self.boundary_profiler.return_recorder(recorder);
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) if is_expected_command_rejection(&error.code) && record_attempt => {
                return self.record_command_rejection(attempt_id, admission, envelope, error);
            }
            Err(error) => return Err(error),
        };
        let next_attempt_id = if record_attempt {
            let (claimed_id, next_attempt_id) = claim_counter(
                self.state.counters.next_command_attempt_id,
                "command attempt ID",
            )?;
            if claimed_id != attempt_id.get() {
                return Err(CanwuError::new(
                    ErrorCode::InvalidSnapshot,
                    "command attempt allocation changed during application",
                ));
            }
            Some(next_attempt_id)
        } else {
            None
        };
        let revision = self.next_state_revision()?;
        let transaction = CommandTransactionCheckpoint::capture(&self.state);
        let event_start = self.state.evidence.events.len();
        self.state.counters.next_command_id = next_command_id;
        self.state.counters.next_correlation_id = next_correlation_id;
        self.invalidate_commitments(prepared.commitment_invalidation());

        if let Err(error) = self.apply_prepared(prepared, command_id, correlation_id) {
            transaction.restore(&mut self.state);
            if is_expected_command_rejection(&error.code) && record_attempt {
                return self.record_command_rejection(attempt_id, admission, envelope, error);
            }
            return Err(error);
        }
        let emitted_events: Vec<_> = self.state.evidence.events[event_start..]
            .iter()
            .map(|event| event.id)
            .collect();
        self.state.metadata.plugin_registration_closed = true;
        self.state.evidence.push_command(CommandRecord {
            id: command_id,
            attempt_id: record_attempt.then_some(attempt_id),
            accepted_at: self.state.scheduler.now,
            envelope: envelope.clone(),
            emitted_events: if record_attempt {
                emitted_events.clone()
            } else {
                Vec::new()
            },
        });
        if let Some(next_attempt_id) = next_attempt_id {
            self.state.counters.next_command_attempt_id = next_attempt_id;
            self.state
                .evidence
                .push_command_attempt(CommandAttemptRecord {
                    id: attempt_id,
                    at: self.state.scheduler.now,
                    revision_before: admission.revision_before,
                    ingress: admission.ingress,
                    request_id: admission.request_id,
                    expected_revision: admission.expected_revision,
                    envelope,
                    outcome: CommandAttemptOutcome::Accepted { command_id },
                });
        }
        self.state.counters.state_revision = revision;
        if let Err(error) = self.refresh_checkpoint_hash() {
            transaction.restore(&mut self.state);
            return Err(error);
        }

        Ok(CommandOutcome::Accepted {
            receipt: CommandReceipt {
                attempt_id: record_attempt.then_some(attempt_id),
                command_id,
                request_id: admission.request_id,
                revision,
                accepted_at: self.state.scheduler.now,
                emitted_events,
            },
        })
    }

    fn ensure_command_ingress_family(&self, ingress: CommandIngress) -> Result<(), CanwuError> {
        let evidence = &self.state.evidence;
        debug_assert_eq!(
            evidence.has_retained_direct_command(),
            evidence
                .commands
                .iter()
                .any(|record| record.attempt_id.is_none()),
            "the command-history index diverged from the retained commands"
        );
        let has_legacy_commands =
            evidence.archived_legacy_commands || evidence.has_retained_direct_command();
        let has_tracked_attempts = evidence.archived_tracked_attempts
            || !evidence.command_attempts.is_empty()
            || !evidence.ingress.is_empty();
        if (ingress == CommandIngress::LegacyDirect && has_tracked_attempts)
            || (ingress != CommandIngress::LegacyDirect && has_legacy_commands)
        {
            return Err(CanwuError::new(
                ErrorCode::MixedCommandIngress,
                "legacy-direct commands and tracked request/replay attempts cannot coexist in one run",
            ));
        }
        Ok(())
    }

    pub(super) fn ensure_canonical_ingress_can_start(&self) -> Result<(), CanwuError> {
        if runtime_has_unqueued_command_history(&self.state) {
            return Err(CanwuError::new(
                ErrorCode::MixedCommandIngress,
                "canonical ingress cannot be added after direct command history",
            ));
        }
        Ok(())
    }

    fn cached_command_outcome(
        &self,
        request_id: Option<CommandRequestId>,
        expected_revision: Option<u64>,
        envelope: &CommandEnvelope,
    ) -> Result<Option<CommandOutcome>, CanwuError> {
        let Some(request_id) = request_id else {
            return Ok(None);
        };
        if self.command_request_retired(request_id) {
            return Ok(Some(CommandOutcome::Rejected {
                rejection: CommandRejection {
                    attempt_id: None,
                    request_id: Some(request_id),
                    retained_revision: self.revision(),
                    rejected_at: self.state.scheduler.now,
                    error: retired_request_error(request_id),
                },
            }));
        }
        if let Some(cached) = self
            .state
            .evidence
            .archived_command_requests
            .get(&request_id)
        {
            let input_hash = canonical_hash(
                "canwu.archive.command.request.v1",
                &(expected_revision, envelope),
            )?;
            if cached.input_hash != input_hash {
                return Ok(Some(CommandOutcome::Rejected {
                    rejection: CommandRejection {
                        attempt_id: None,
                        request_id: Some(request_id),
                        retained_revision: self.revision(),
                        rejected_at: self.state.scheduler.now,
                        error: CanwuError::new(
                            ErrorCode::IdempotencyConflict,
                            "this command request ID was already used for different input",
                        ),
                    },
                }));
            }
            return Ok(Some(cached.outcome.clone()));
        }
        let evidence = &self.state.evidence;
        debug_assert_eq!(
            evidence
                .retained_attempt_for_request(request_id)
                .map(|attempt| attempt.id),
            evidence
                .command_attempts
                .iter()
                .find(|attempt| attempt.request_id == Some(request_id))
                .map(|attempt| attempt.id),
            "the command-history index diverged from the retained attempts"
        );
        let Some(attempt) = evidence.retained_attempt_for_request(request_id) else {
            return Ok(None);
        };
        if attempt.expected_revision != expected_revision || &attempt.envelope != envelope {
            return Ok(Some(CommandOutcome::Rejected {
                rejection: CommandRejection {
                    attempt_id: None,
                    request_id: Some(request_id),
                    retained_revision: self.revision(),
                    rejected_at: self.state.scheduler.now,
                    error: CanwuError::new(
                        ErrorCode::IdempotencyConflict,
                        "this command request ID was already used for different input",
                    ),
                },
            }));
        }
        Ok(Some(self.command_outcome_from_attempt(attempt)?))
    }

    /// The earliest attempt time whose outcome still answers a retry: `now`
    /// minus the run's request outcome retention, as the settled-boundary
    /// ledger keeps its horizon.
    pub(super) fn request_outcomes_kept_from(&self) -> SimTime {
        super::boundary_window::kept_from(
            self.state.scheduler.now,
            self.state
                .metadata
                .run_configuration
                .request_outcome_retention(),
        )
    }

    /// Whether a tracked command request is retired at the current time.
    pub(super) fn command_request_retired(&self, request_id: CommandRequestId) -> bool {
        self.state
            .evidence
            .command_request_retired(request_id, self.request_outcomes_kept_from())
    }

    pub(super) fn command_outcome_from_attempt(
        &self,
        attempt: &CommandAttemptRecord,
    ) -> Result<CommandOutcome, CanwuError> {
        let request_id = attempt.request_id.ok_or_else(|| {
            invalid_snapshot_error("tracked command attempt is missing its request ID")
        })?;
        let committed_revision = attempt.revision_before.checked_add(1).ok_or_else(|| {
            invalid_snapshot_error("cached command attempt revision is exhausted")
        })?;
        match &attempt.outcome {
            CommandAttemptOutcome::Accepted { command_id } => {
                let retained_number = command_id
                    .get()
                    .checked_sub(self.state.evidence.archived.command_count)
                    .and_then(|value| value.checked_sub(1))
                    .ok_or_else(|| {
                        invalid_snapshot_error(
                            "accepted command attempt references archived command evidence",
                        )
                    })?;
                let index = usize::try_from(retained_number).map_err(|_| {
                    invalid_snapshot_error(
                        "accepted command attempt exceeds the retained command index space",
                    )
                })?;
                let record = self
                    .state
                    .evidence
                    .commands
                    .get(index)
                    .filter(|record| record.id == *command_id)
                    .ok_or_else(|| {
                        invalid_snapshot_error(
                            "accepted command attempt references a missing command",
                        )
                    })?;
                Ok(CommandOutcome::Accepted {
                    receipt: CommandReceipt {
                        attempt_id: Some(attempt.id),
                        command_id: *command_id,
                        request_id: Some(request_id),
                        revision: committed_revision,
                        accepted_at: record.accepted_at,
                        emitted_events: record.emitted_events.clone(),
                    },
                })
            }
            CommandAttemptOutcome::Rejected { error } => Ok(CommandOutcome::Rejected {
                rejection: CommandRejection {
                    attempt_id: Some(attempt.id),
                    request_id: Some(request_id),
                    retained_revision: committed_revision,
                    rejected_at: attempt.at,
                    error: error.clone(),
                },
            }),
        }
    }

    /// Records the nested command of a refused decision as a rejected
    /// attempt, so that the decision takes one revision whether or not it is
    /// admitted (G-121). The error is the first that admission's own ingress
    /// checks would give the command (its authority, its run policy and
    /// revision, its time), which is what snapshot validation re-derives, and
    /// otherwise `refusal`, the decision's. The command never runs.
    pub(super) fn refuse_decision_command(
        &mut self,
        request: CommandRequest,
        refusal: CanwuError,
    ) -> Result<CommandOutcome, CanwuError> {
        let CommandRequest {
            request_id,
            expected_revision,
            envelope,
        } = request;
        let admission = CommandAdmission {
            request_id: Some(request_id),
            expected_revision: Some(expected_revision),
            expected_time: envelope.expected_time,
            revision_before: self.revision(),
            ingress: CommandIngress::LiveRequest,
        };
        let (value, _) = claim_counter(
            self.state.counters.next_command_attempt_id,
            "command attempt ID",
        )?;
        let error = match resolve_command_authority(&envelope) {
            Err(error) => error,
            Ok(authority) => {
                match self.validate_command_ingress(&envelope.issuer, &authority, admission) {
                    Err(error) => error,
                    Ok(()) => match envelope.expected_time {
                        Some(expected_time) if expected_time != self.state.scheduler.now => {
                            CanwuError::new(
                                ErrorCode::SimulationTimeConflict,
                                format!(
                                    "command expected time {expected_time}, but simulation is at {}",
                                    self.state.scheduler.now
                                ),
                            )
                        }
                        _ => refusal,
                    },
                }
            }
        };
        if !is_expected_command_rejection(&error.code) {
            return Err(error);
        }
        self.record_command_rejection(CommandAttemptId::new(value), admission, envelope, error)
    }

    fn record_command_rejection(
        &mut self,
        attempt_id: CommandAttemptId,
        admission: CommandAdmission,
        envelope: CommandEnvelope,
        error: CanwuError,
    ) -> Result<CommandOutcome, CanwuError> {
        let (claimed_id, next_attempt_id) = claim_counter(
            self.state.counters.next_command_attempt_id,
            "command attempt ID",
        )?;
        if claimed_id != attempt_id.get() {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "command attempt allocation changed during rejection",
            ));
        }
        let revision = self.next_state_revision()?;
        let attempt = CommandAttemptRecord {
            id: attempt_id,
            at: self.state.scheduler.now,
            revision_before: admission.revision_before,
            ingress: admission.ingress,
            request_id: admission.request_id,
            expected_revision: admission.expected_revision,
            envelope,
            outcome: CommandAttemptOutcome::Rejected {
                error: error.clone(),
            },
        };
        let transaction = RejectionTransactionCheckpoint::capture(&self.state);
        self.state.counters.next_command_attempt_id = next_attempt_id;
        self.state.counters.state_revision = revision;
        self.state.metadata.plugin_registration_closed = true;
        self.state.evidence.push_command_attempt(attempt);
        if let Err(hash_error) = self.refresh_checkpoint_hash() {
            transaction.restore(&mut self.state);
            return Err(hash_error);
        }
        Ok(CommandOutcome::Rejected {
            rejection: CommandRejection {
                attempt_id: Some(attempt_id),
                request_id: admission.request_id,
                retained_revision: revision,
                rejected_at: self.state.scheduler.now,
                error,
            },
        })
    }

    fn validate_command_ingress(
        &self,
        issuer: &Issuer,
        authority: &CommandAuthority,
        admission: CommandAdmission,
    ) -> Result<(), CanwuError> {
        validate_command_ingress_policy(
            &self.state.metadata.run_configuration,
            self.seat_binding(),
            issuer,
            authority,
            admission,
            &|entity| runtime_entity_exists(&self.state, entity),
        )
    }

    pub fn advance_canonical(
        &mut self,
        duration: SimDuration,
    ) -> Result<Vec<BoundaryReceipt>, CanwuError> {
        self.ensure_runtime_ready()?;
        if duration.is_negative() {
            return Err(CanwuError::new(
                ErrorCode::InvalidDuration,
                "canonical simulation time cannot advance by a negative duration",
            ));
        }
        let target = self
            .state
            .scheduler
            .now
            .checked_add(duration)
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidDuration,
                    "canonical simulation target time exceeds the supported range",
                )
            })?;
        let mut receipts = Vec::new();
        while let Some(next_due) = self.next_canonical_due_time()
            && next_due <= target
        {
            let at = next_due.max(self.state.scheduler.now);
            receipts.push(self.settle_boundary(BoundaryRequest::at(at))?);
        }
        if self.state.scheduler.now < target {
            self.advance_to(target)?;
        }
        Ok(receipts)
    }

    pub fn step_canonical(&mut self) -> Result<Option<BoundaryReceipt>, CanwuError> {
        self.ensure_runtime_ready()?;
        let Some(next_due) = self.next_canonical_due_time() else {
            return Ok(None);
        };
        self.settle_boundary(BoundaryRequest::at(next_due.max(self.state.scheduler.now)))
            .map(Some)
    }

    fn next_canonical_due_time(&self) -> Option<SimTime> {
        let scheduled = self.state.scheduler.actions.keys().next().map(|key| key.at);
        let ingress = self
            .state
            .scheduler
            .pending_ingress
            .get_min()
            .map(|key| key.due_at);
        match (scheduled, ingress) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (Some(value), None) | (None, Some(value)) => Some(value),
            (None, None) => None,
        }
    }

    pub(super) fn take_due_ingress(&mut self, at: SimTime) -> Vec<IngressId> {
        let mut admitted = Vec::new();
        while self
            .state
            .scheduler
            .pending_ingress
            .get_min()
            .is_some_and(|key| key.due_at <= at)
        {
            let key = self
                .state
                .scheduler
                .pending_ingress
                .remove_min()
                .expect("pending ingress was checked as non-empty");
            admitted.push(key.id);
        }
        admitted
    }
}
