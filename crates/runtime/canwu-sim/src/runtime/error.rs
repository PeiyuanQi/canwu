use super::EntityRef;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt::{Display, Formatter};

/// Why an engine operation failed.
///
/// New variants may be added in any release, so a `match` outside this crate
/// needs a wildcard arm.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorCode {
    ActorNotFound,
    ArchiveNotReady,
    /// A restore or audit of a plugin archive met an object that an archive
    /// horizon (G-138) let a sweep delete: the save predates the store's
    /// horizon, and only the latest save lineage restores after a sweep.
    ArchiveBehindHorizon,
    ArmyNotFound,
    DestinationNotFound,
    DuplicateBoundaryWriter,
    DuplicateDomainRecord,
    DuplicateDomainRecordKind,
    DuplicatePlugin,
    DuplicatePluginCommand,
    DuplicatePluginIngress,
    DuplicatePluginSystem,
    DuplicateStateOwner,
    DuplicateReservationOfferer,
    EntityNotFound,
    DomainRecordNotFound,
    DomainRecordReferenced,
    DomainRecordVersionConflict,
    /// A create named an ID at or below the watermark of a kind that mints
    /// its identities in order (`DomainRecordIdentityReuse::Watermarked`):
    /// the identity is used, or was skipped, and can never be created. The
    /// plugin that mints from a host's input checks
    /// `SimulationView::domain_record_watermark` first and records its own
    /// rejection, as it checks for an existing record.
    DomainRecordIdentityBelowWatermark,
    InvalidAuthority,
    InvalidArchive,
    InvalidBoundary,
    InvalidDecision,
    InvalidDuration,
    InvalidDomainRecord,
    InvalidKnowledgeHolder,
    InvalidKnowledgeRecord,
    InvalidKnowledgeSchema,
    InvalidKnowledgeAuthority,
    KnowledgeLimitExceeded,
    KnowledgeReadCutUnavailable,
    KnowledgeRecordNotFound,
    UndeclaredKnowledgeWrite,
    EvidenceUnavailable,
    EvidenceContentUnavailable,
    DuplicateKnowledgeRecordKind,
    InvalidRandomOperationEvidence,
    RandomOperationConflict,
    /// An idempotency key, such as a command request ID, was already used for
    /// different input. A host that reads this as "the command request ID is
    /// taken" reads [`Self::RequestOutcomeRetired`] the same way.
    IdempotencyConflict,
    /// The command request with this ID settled before the run's request
    /// outcome retention: its outcome is no longer kept, so the engine cannot
    /// tell an exact retry from a reused ID, and the ID stays used for the
    /// run. A host that needs the outcome reads it from the receipt it was
    /// given; a new request needs a new ID.
    RequestOutcomeRetired,
    /// A read of domain-record changes since a boundary that the run's
    /// record change window (`RunConfiguration::record_change_window`) no
    /// longer covers: changes after it may have left the index, so the read
    /// answers nothing rather than a partial page. A reader that falls this
    /// far behind re-reads the records it waits on.
    RecordChangeWindowExceeded,
    InteractionReadOnly,
    /// A host read named something the run does not have, such as an
    /// archive no active plugin owns ([`crate::Simulation::archive_pins`]).
    InvalidInput,
    InvalidPayload,
    InvalidPluginRegistration,
    InvalidRandomDraw,
    InvalidRandomStream,
    InvalidRunConfiguration,
    InvalidRunManifest,
    InvalidSnapshot,
    IdentifierExhausted,
    LegacyReplayUnavailable,
    /// A run restored from a continuation checkpoint, or one that released
    /// its evidence (`release_evidence`), was asked for history before its
    /// base: a full snapshot, a replay journal, or a compact or paged
    /// checkpoint. Write such a save before the first release, or save with
    /// a continuation checkpoint.
    HistoryUnavailable,
    LateIngress,
    MissingIdempotencyKey,
    MixedCommandIngress,
    NoRoute,
    PluginCommandNotFound,
    PluginManifestMismatch,
    PluginNotActive,
    PluginPanicked,
    PluginRegistrationClosed,
    QueryBudgetExceeded,
    ReplayMismatch,
    ReplayEnvironmentMismatch,
    /// A paged-checkpoint restore would assemble more bytes than its
    /// [`crate::PagedRestoreBudget`] allows. Nothing was restored. A host
    /// that trusts the checkpoint restores it again with a larger budget,
    /// such as the checkpoint's `assembled_bytes`.
    RestoreBudgetExceeded,
    /// The caller of a cancellable restore set its flag before the restore
    /// was complete
    /// ([`crate::CompactedSimulation::from_continuation_checkpoint_json_verified_cancellable`]).
    /// Nothing was restored, and it says nothing about the checkpoint: the
    /// same restore can be started again.
    RestoreCancelled,
    SimulationRevisionConflict,
    SimulationTimeConflict,
    StaleSealToken,
    StatePageUnavailable,
    SynchronousReactionLimit,
    UndeclaredRandomStream,
    UndeclaredStateRead,
    UndeclaredStateWrite,
    UnsupportedSnapshotVersion,
    UnsupportedRandomDrawAddress,
    ValueOutOfRange,
    /// A command or decision issuer resolves to a person who is not alive or
    /// is detained or captive.
    IssuerUnavailable,
    /// A decision maker resolves to a person who is not alive or is detained
    /// or captive.
    DecisionMakerUnavailable,
    /// Boundary proposals exceed the run's rule-evaluation trace limits.
    EvaluationTraceLimitExceeded,
    /// A transition manifest ready at the boundary was staged by some, but
    /// not all, of its listed participants. The message names the manifest
    /// and the missing participant plugins; the whole boundary rolled back.
    ///
    /// A retry of the same boundary with the same inputs fails the same way.
    /// A ready boundary in which no participant stages, for example one
    /// settled with a cadence under which no participant system runs,
    /// expires the manifest instead; the coordinator may then register a new
    /// attempt.
    TransitionParticipantMissing,
    /// A transition manifest's `expected_pre` or `expected_post` version
    /// differs from the version the boundary holds or produces. The message
    /// names the manifest and each mismatched record, which are also listed
    /// in `related_entities`; the whole boundary rolled back. Recovery is the
    /// same as for [`Self::TransitionParticipantMissing`].
    TransitionVersionMismatch,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CanwuError {
    pub code: ErrorCode,
    pub message: String,
    pub related_entities: Vec<EntityRef>,
}

impl CanwuError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            related_entities: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_entity(mut self, entity: EntityRef) -> Self {
        self.related_entities.push(entity);
        self
    }
}

impl Display for CanwuError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}: {}",
            error_code_name(&self.code),
            self.message
        )
    }
}

impl Error for CanwuError {}

const fn error_code_name(code: &ErrorCode) -> &'static str {
    match code {
        ErrorCode::ActorNotFound => "actor_not_found",
        ErrorCode::ArchiveNotReady => "archive_not_ready",
        ErrorCode::ArchiveBehindHorizon => "archive_behind_horizon",
        ErrorCode::ArmyNotFound => "army_not_found",
        ErrorCode::DestinationNotFound => "destination_not_found",
        ErrorCode::DuplicateBoundaryWriter => "duplicate_boundary_writer",
        ErrorCode::DuplicateDomainRecord => "duplicate_domain_record",
        ErrorCode::DuplicateDomainRecordKind => "duplicate_domain_record_kind",
        ErrorCode::DuplicatePlugin => "duplicate_plugin",
        ErrorCode::DuplicatePluginCommand => "duplicate_plugin_command",
        ErrorCode::DuplicatePluginIngress => "duplicate_plugin_ingress",
        ErrorCode::DuplicatePluginSystem => "duplicate_plugin_system",
        ErrorCode::DuplicateStateOwner => "duplicate_state_owner",
        ErrorCode::DuplicateReservationOfferer => "duplicate_reservation_offerer",
        ErrorCode::EntityNotFound => "entity_not_found",
        ErrorCode::DomainRecordNotFound => "domain_record_not_found",
        ErrorCode::DomainRecordReferenced => "domain_record_referenced",
        ErrorCode::DomainRecordIdentityBelowWatermark => "domain_record_identity_below_watermark",
        ErrorCode::DomainRecordVersionConflict => "domain_record_version_conflict",
        ErrorCode::InvalidAuthority => "invalid_authority",
        ErrorCode::InvalidArchive => "invalid_archive",
        ErrorCode::InvalidBoundary => "invalid_boundary",
        ErrorCode::InvalidDecision => "invalid_decision",
        ErrorCode::InvalidDuration => "invalid_duration",
        ErrorCode::InvalidDomainRecord => "invalid_domain_record",
        ErrorCode::InvalidKnowledgeHolder => "invalid_knowledge_holder",
        ErrorCode::InvalidKnowledgeRecord => "invalid_knowledge_record",
        ErrorCode::InvalidKnowledgeSchema => "invalid_knowledge_schema",
        ErrorCode::InvalidKnowledgeAuthority => "invalid_knowledge_authority",
        ErrorCode::KnowledgeLimitExceeded => "knowledge_limit_exceeded",
        ErrorCode::KnowledgeReadCutUnavailable => "knowledge_read_cut_unavailable",
        ErrorCode::KnowledgeRecordNotFound => "knowledge_record_not_found",
        ErrorCode::UndeclaredKnowledgeWrite => "undeclared_knowledge_write",
        ErrorCode::EvidenceUnavailable => "evidence_unavailable",
        ErrorCode::EvidenceContentUnavailable => "evidence_content_unavailable",
        ErrorCode::DuplicateKnowledgeRecordKind => "duplicate_knowledge_record_kind",
        ErrorCode::InvalidRandomOperationEvidence => "invalid_random_operation_evidence",
        ErrorCode::RandomOperationConflict => "random_operation_conflict",
        ErrorCode::IdempotencyConflict => "idempotency_conflict",
        ErrorCode::RequestOutcomeRetired => "request_outcome_retired",
        ErrorCode::RecordChangeWindowExceeded => "record_change_window_exceeded",
        ErrorCode::InteractionReadOnly => "interaction_read_only",
        ErrorCode::InvalidInput => "invalid_input",
        ErrorCode::InvalidPayload => "invalid_payload",
        ErrorCode::InvalidPluginRegistration => "invalid_plugin_registration",
        ErrorCode::InvalidRandomDraw => "invalid_random_draw",
        ErrorCode::InvalidRandomStream => "invalid_random_stream",
        ErrorCode::InvalidRunConfiguration => "invalid_run_configuration",
        ErrorCode::InvalidRunManifest => "invalid_run_manifest",
        ErrorCode::InvalidSnapshot => "invalid_snapshot",
        ErrorCode::IdentifierExhausted => "identifier_exhausted",
        ErrorCode::LegacyReplayUnavailable => "legacy_replay_unavailable",
        ErrorCode::HistoryUnavailable => "history_unavailable",
        ErrorCode::LateIngress => "late_ingress",
        ErrorCode::MissingIdempotencyKey => "missing_idempotency_key",
        ErrorCode::MixedCommandIngress => "mixed_command_ingress",
        ErrorCode::NoRoute => "no_route",
        ErrorCode::PluginCommandNotFound => "plugin_command_not_found",
        ErrorCode::PluginManifestMismatch => "plugin_manifest_mismatch",
        ErrorCode::PluginNotActive => "plugin_not_active",
        ErrorCode::PluginPanicked => "plugin_panicked",
        ErrorCode::PluginRegistrationClosed => "plugin_registration_closed",
        ErrorCode::QueryBudgetExceeded => "query_budget_exceeded",
        ErrorCode::ReplayMismatch => "replay_mismatch",
        ErrorCode::ReplayEnvironmentMismatch => "replay_environment_mismatch",
        ErrorCode::RestoreBudgetExceeded => "restore_budget_exceeded",
        ErrorCode::RestoreCancelled => "restore_cancelled",
        ErrorCode::SimulationRevisionConflict => "simulation_revision_conflict",
        ErrorCode::SimulationTimeConflict => "simulation_time_conflict",
        ErrorCode::StaleSealToken => "stale_seal_token",
        ErrorCode::StatePageUnavailable => "state_page_unavailable",
        ErrorCode::SynchronousReactionLimit => "synchronous_reaction_limit",
        ErrorCode::UndeclaredRandomStream => "undeclared_random_stream",
        ErrorCode::UndeclaredStateRead => "undeclared_state_read",
        ErrorCode::UndeclaredStateWrite => "undeclared_state_write",
        ErrorCode::UnsupportedSnapshotVersion => "unsupported_snapshot_version",
        ErrorCode::UnsupportedRandomDrawAddress => "unsupported_random_draw_address",
        ErrorCode::ValueOutOfRange => "value_out_of_range",
        ErrorCode::IssuerUnavailable => "issuer_unavailable",
        ErrorCode::DecisionMakerUnavailable => "decision_maker_unavailable",
        ErrorCode::EvaluationTraceLimitExceeded => "evaluation_trace_limit_exceeded",
        ErrorCode::TransitionParticipantMissing => "transition_participant_missing",
        ErrorCode::TransitionVersionMismatch => "transition_version_mismatch",
    }
}
