mod archive_cache;
mod archive_pins;
mod boundary;
mod boundary_window;
mod continuation;
mod decision;
mod error;
mod evaluation;
mod event_payloads;
#[cfg(feature = "continuation-gate")]
mod gate;
mod hashing;
mod ingress;
mod knowledge;
mod known_fields;
mod legacy_world;
mod maintenance;
mod manifest;
mod page_store;
mod persistence;
mod persons;
mod plugins;
mod policy;
mod profile;
mod random;
mod record_changes;
mod records;
mod replay;
mod restore_cancel;
mod restore_stages;
mod revision;
mod scenario;
mod scheduling;
mod seat;
mod settlement;
mod state;
mod stream_hash;
mod transactions;
mod transitions;
mod validation;
mod view;
mod watched_json;

pub use hashing::{canonical_byte_hash, canonical_hash};

pub use archive_cache::{
    ArchiveAttachment, ArchiveObjectCache, ArchiveObjectCacheHandle, ArchiveObjectTier,
    ArchiveScopeSlot, DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES,
};
pub use archive_pins::{
    ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX, ArchivePin, ArchivePinHolder, ArchivePinSet, ArchivePins,
    PluginArchivePinParticipant,
};
pub use boundary::{
    BoundaryChange, BoundaryContext, BoundaryDirective, BoundaryEmission, BoundaryEmissionKind,
    BoundaryIngressGeneration, BoundaryKnowledgeChange, BoundaryProposal, BoundaryReceipt,
    BoundaryRecord, BoundaryRequest, BoundarySystemContract, BoundarySystemHandler,
    HolderPublication, KnowledgePublicationGroup, KnowledgeSupersession, KnowledgeWriteGrant,
    OutboxEntry, PluginIngressTarget, RandomDecisionResolution, ReservationAllocation,
    ReservationDisposition, ReservationOffer, ReservationOfferRecord, ReservationPoolKey,
    ReservationRef, ReservationRequest, ReservationRequestRecord,
};
pub use boundary_window::{
    BoundaryIngressCount, BoundaryIngressKind, BoundaryIngressOrigin, BoundarySummary,
    BoundaryWindow, MAX_BOUNDARY_SCHEDULE_HORIZON,
};
pub use canwu_core::{
    DomainRecordVersionRef, DomainRecordVersionSource, EvaluationTerm, EvaluationTraceRecord,
    EvidenceRef, HolderKnowledgeRecordId, KnowledgeHolderPolicy, KnowledgeHolderRef,
    KnowledgeRecordId, KnowledgeRecordKind, KnowledgeSchemaId,
};
pub use canwu_decision::{
    ControllerDecision, DECISION_ARCHIVE_BUCKET_PAGE_FORMAT_VERSION,
    DECISION_ARCHIVE_FORMAT_VERSION, DecisionAction, DecisionArchiveBlob,
    DecisionArchiveBucketPage, DecisionArchivePageKey, DecisionArchiveProvider,
    DecisionArchiveReceipt, DecisionArchiveRecord, DecisionArchiveStore,
    DecisionArchiveStoreOutcome, DecisionAttemptErrorCode, DecisionAttemptOutcome,
    DecisionAttemptRecord, DecisionAuthority, DecisionContext, DecisionController,
    DecisionControllerBinding, DecisionCustodyAddress, DecisionError, DecisionErrorCode,
    DecisionExternalEvidence, DecisionFactorContribution, DecisionHistoryCursor,
    DecisionHistoryKey, DecisionHistoryLocation, DecisionHistoryPage, DecisionHistoryQueryBudget,
    DecisionHotState, DecisionLocatorScaleMetrics, DecisionMutation, DecisionOption,
    DecisionOptionEvaluation, DecisionOptionWeight, DecisionOutcome, DecisionPolicy,
    DecisionPolicyIdentity, DecisionPolicyKind, DecisionRandomEvidence, DecisionRule,
    DecisionStage, DecisionState, DecisionTicket, DecisionTicketDraft, DecisionTicketState,
    DecisionTrace, ExternalDecisionOption, ExternalDecisionRequest, ExternalDecisionResponse,
    ExternalPolicy, GuardedUtilityPolicy, HumanDecisionResponse, HumanPolicy, LlmModelIdentity,
    LlmPolicy, MAX_DECISION_ARCHIVE_BATCH_ENTRIES, MAX_DECISION_HISTORY_PAGE_BYTES,
    MAX_DECISION_HISTORY_PAGE_SIZE, OrderedRulePolicy, PersistentDecisionLog, PolicyDecision,
    PreparedDecisionArchive, QueuedExternalPolicy, QueuedHumanPolicy, QueuedLlmPolicy, RuleChoice,
    RulePolicy, TraceLocatorScaleMetrics, UtilityEvaluator, UtilityPolicy, UtilityProfile,
    VerifiedDecisionArchiveCommit, WeightedUtilityEvaluator, WeightedUtilityPolicy,
    format8_decision_locator_scale_probe, format8_trace_locator_scale_probe,
};
pub use continuation::{
    BoundaryIngressProvenance, CONTINUATION_CHECKPOINT_FORMAT_VERSION, ContinuationBase,
    ContinuationCheckpoint, CurrentRecordVersion, EvidenceRelease, EvidenceTimeRun, EvidenceTimes,
    HistoryFlags, JournalFrontier, JournalFrontiers, PinnedEvidenceRecords, PinnedRecordVersion,
    PluginIngressProvenanceFact, PluginIngressStatus, RequestIndex, RetiredRequestRange,
    SettledCommandRequest, SettledDecisionRequest, SettledQueuedCommand, UnadmittedEvidence,
};
pub use decision::{
    DECISION_REQUEST_COMMITMENT_DOMAIN, DECISION_REVISION_MISALIGNED, DecisionEvaluation,
    DecisionIngressRequest, PreparedDecisionIngress,
};
pub use evaluation::{BoundaryEvaluationTrace, EvaluationLimitsV1};
pub use ingress::{
    IngressCancellationAuthority, IngressClass, IngressPayload, IngressReceipt, IngressRecord,
    MAX_INGRESS_CANCELLATION_REASON_BYTES, MaintenanceChangeRecord, MaintenanceDisposition,
    MaintenanceIngressRequest, MaintenanceRejectionReceipt, PluginArchiveRetention,
    PluginIngressDescriptor, PluginIngressPermit, PluginIngressRequest,
};
pub use knowledge::{
    KnowledgeHeads, KnowledgeLimitsV1, KnowledgePublicationBudget, KnowledgePublicationReservation,
    KnowledgeSubjectSchema, KnowledgeSubjectTargetKind, PluginKnowledgeSchema,
};
pub use maintenance::{
    MAX_OWNER_AUTHORIZED_MUTATIONS, MAX_OWNER_AUTHORIZED_PARTICIPANTS,
    OWNER_AUTHORIZED_MAINTENANCE_FORMAT_VERSION, OwnerAuthorizedMaintenanceDraft,
    OwnerAuthorizedMaintenanceRequest, OwnerAuthorizedMutation, OwnerAuthorizedParticipantDraft,
    OwnerAuthorizedParticipantProposal, OwnerAuthorizedParticipantRole,
    OwnerAuthorizedRecordExpectation, VerifiedOwnerAuthorizedMaintenanceCommit,
};
pub use manifest::{ArtifactManifest, RUN_MANIFEST_FORMAT_VERSION, RunManifest};
pub use page_store::{
    MAX_PAGED_RECORD_BYTES, MAX_STATE_DELTA_PAGES, MAX_STATE_PAGE_BYTES, PagedRestoreBudget,
    PreparedStateDelta, STATE_PAGE_CODEC, STATE_PAGE_FORMAT_VERSION,
    STATE_PAGE_RETENTION_FORMAT_VERSION, STATE_PAGE_VALUE_CHUNK_BYTES, StatePageBlob,
    StatePageProvider, StatePageRetentionHandle, StatePageRetentionLedger, StatePageRetentionPhase,
    StatePageStore, prepare_state_delta, state_page_id, verify_state_delta,
};
pub use persistence::{
    ArchiveProvider, ArchiveReachabilityManifest, ArchiveStore, ArchiveStoreOutcome,
    ArchivedEvidenceLocator, ArchivedEvidenceReceipt, ArchivedPluginIngressProvenance,
    ArchivedSegmentHeader, CHECKPOINT_JOURNAL_FORMAT_VERSION, CheckpointJournal,
    CompactedSimulation, EvidenceArchiveIndex, EvidenceCursor, EvidenceDependency,
    EvidenceIndexEntry, EvidenceItemLocator, EvidenceJournalKind, EvidenceJournalRoots,
    EvidenceJournalSegment, EvidenceNestedLocator, EvidenceRequirement, EvidenceSealToken,
    IDENTITY_EVIDENCE_DEPENDENCIES_FIELD, IDENTITY_EVIDENCE_DEPENDENCIES_FORMAT_VERSION,
    IdentityEvidenceDependenciesV1, PAGED_CHECKPOINT_FORMAT_VERSION,
    PAYLOAD_REQUIRED_EVIDENCE_CONTINUATION_FIELD,
    PAYLOAD_REQUIRED_EVIDENCE_CONTINUATION_FORMAT_VERSION, PagedCheckpointScaleMetrics,
    PagedSimulationCheckpoint, PayloadRequiredEvidenceContinuationV1,
    PortablePagedSimulationCheckpoint, PreparedEvidenceSeal, PreparedPagedSimulationCheckpoint,
    ReplayJournal, SimulationCheckpoint, SimulationSnapshot, format8_paged_checkpoint_scale_probe,
    identity_evidence_dependencies_property_v1, payload_required_evidence_continuation_property_v1,
};
pub use persons::{
    BoundaryCreatedPerson, BoundaryPersonAvailabilityChange, BoundaryPersonCreation,
    CONTROLLER_AUTHORITY_UNAVAILABLE_REASON, CUSTODY_ENDED_REASON, CUSTODY_TRANSFERRED_REASON,
    CreatedPerson, CustodyState, DECISION_MAKER_DEAD_REASON, DECISION_MAKER_UNAVAILABLE_REASON,
    LifeState, PersonAvailability, PersonDraft, PersonPlacement,
};
pub use plugins::{
    MaintenanceDependencyResolverDescriptor, OwnerAuthorizedMaintenanceParticipant,
    PluginArchiveObjectProvider, PluginArchiveReachabilityParticipant,
};
pub use policy::{
    CommandPolicyContext, ControllerPolicy, DEFAULT_REQUEST_OUTCOME_RETENTION, InteractionPolicy,
    MAX_REQUEST_OUTCOME_RETENTION, ObservationPolicy, RUN_CONFIGURATION_FORMAT_VERSION,
    RunConfiguration, RunConfigurationSnapshot, RunPurpose, SeatBinding, SeatPolicy, TracePolicy,
};
pub use profile::{
    BoundaryEnginePhase, BoundaryEngineTiming, BoundaryHandlerKind, BoundaryHandlerTiming,
    BoundaryProfile, BoundaryProfileBatch, MAX_PLUGIN_HOST_DIAGNOSTIC_DETAIL_BYTES,
    MAX_PLUGIN_HOST_DIAGNOSTIC_KEYS, MAX_PLUGIN_HOST_DIAGNOSTIC_NAME_BYTES,
    MAX_RETAINED_BOUNDARY_PROFILES, MAX_RETAINED_PLUGIN_HOST_DIAGNOSTICS, PluginHostDiagnostic,
    PluginHostDiagnostics,
};
pub use random::{
    KeyedDrawEntry, KeyedDrawRetirement, RandomAlgorithm, RandomDrawAddress, RandomDrawOutcome,
    RandomDrawProducer, RandomDrawRecord, RandomOperationAddressV1, RandomOperationDraw,
    RandomOperationTarget, RandomSample, RandomStreamKey, RandomStreamState,
};
pub use record_changes::{
    DomainRecordChangeCursor, DomainRecordChangeEntry, DomainRecordChangeKind,
    DomainRecordChangePage, DomainRecordKindsChanged, MAX_RECORD_CHANGE_WINDOW,
};
pub use records::{
    DomainRecord, DomainRecordChange, DomainRecordClass, DomainRecordCommitmentRoots,
    DomainRecordDraft, DomainRecordIdentityReuse, DomainRecordLifecycle, DomainRecordMutation,
    DomainRecordMutationPolicy, DomainRecordOperation, DomainRecordPageRoots, DomainRecordSchema,
    DomainReference, DomainReferenceSchema, DomainReferenceTarget, DomainReferenceTargetKind,
    PatriciaStoreMetrics, PersistentDomainRecordStore, format8_patricia_scale_probe,
};
#[cfg(feature = "restore-stages")]
#[doc(hidden)]
pub use restore_stages::observe_restore_stages;
pub use seat::{
    BoundarySeatRebinding, SEAT_REBOUND_REASON, SeatRebindingOutcome, SeatRebindingRequest,
};
pub use transitions::{
    MAX_PENDING_TRANSITION_MANIFESTS, MAX_PENDING_TRANSITION_MANIFESTS_PER_COORDINATOR,
    MAX_TRANSITION_EXPECTED_VERSIONS, MAX_TRANSITION_LINEAGE_ID_BYTES, MAX_TRANSITION_PARTICIPANTS,
    MAX_TRANSITION_READY_HORIZON, PendingTransitionManifest, TransitionAuditOutcome,
    TransitionAuditRecord, TransitionManifest, TransitionManifestId, TransitionParticipant,
    TransitionParticipantAudit, TransitionRecordVersion,
};

use canwu_core::collections::{PersistentList, PersistentOrdMap, PersistentOrdSet};
use canwu_core::{
    ArmyId, BoundaryId, CommandAttemptId, CommandId, CommandRequestId, DecisionRequestId,
    DecisionTicketId, DecisionTraceId, DeterministicRng, DomainRecordKind, DomainRecordRef,
    DomainRecordType, EntityRef, EventId, FieldSchema, GovernmentId, IngressId, LetterId, PersonId,
    RandomDrawId, ResourceId, RouteId, SchemaRegistry, TerritoryId, TypeSchema,
    TypedDomainRecordRef,
};
pub use canwu_event::{CauseRef, EventAudience, EventKind, SimEvent};
pub use canwu_knowledge::{
    ActorKnowledge, ArmyKnowledge, BodiesById, CurrentRecords, EstimateRange, HolderEntriesIter,
    HolderEntry, HolderLedger, HolderLedgers, HolderLedgersIter, HolderRecordsIter,
    KNOWLEDGE_COMMITMENT_CHUNK_ENTRIES, KnowledgeBodyDigest, KnowledgeCursor,
    KnowledgeEncodingError, KnowledgeHistoryView, KnowledgeOrigin, KnowledgeQuery,
    KnowledgeReadCut, KnowledgeRecord, KnowledgeRecordBody, KnowledgeRecordDraft,
    KnowledgeRecordView, KnowledgeRetention, KnowledgeSnapshot, KnowledgeSource, KnowledgeSubject,
    KnowledgeSubjectTarget,
};
use canwu_time::{SimDuration, SimTime};
pub use legacy_world::{
    Army, Government, LetterCargo, LetterStatus, MapPoint, Person, PersonTransitState, Route,
    Territory, TransitState, WorldSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use event_payloads::{
    DebugFieldChanged, KNOWLEDGE_PUBLISHED, KnowledgePublished, MoveOrdered, PLUGIN,
    PersonMoveOrdered, RuntimeEventPayload,
};
#[cfg(test)]
use hashing::compute_boundary_hash;
use hashing::{
    ControlCommitmentMaterial, StateHashMaterial, authoritative_run_identity,
    boundary_state_hash_for_commitments, checkpoint_hash_for_commitments,
    checkpoint_hash_for_configuration, commitment_roots_are_canonical, compute_boundary_hash_with,
    decision_commitment_root, identity_commitment_root, is_canonical_hash,
    knowledge_actor_commitment_root, knowledge_commitment_root_from_parts,
    plugin_component_commitment_root, random_stream_commitment_root, runtime_commitment_roots,
    scheduler_commitment_root, snapshot_boundary_head_state_hash, snapshot_checkpoint_hash,
    snapshot_commitment_roots, snapshot_is_at_boundary_head, state_hash, world_commitment_root,
};
use ingress::IngressQueueKey;
use restore_cancel::RestoreCancel;
use revision::{
    PersistedAdmissionCursors, authoritative_revision_count, boundaries_before_attempts,
};
use settlement::{
    PendingBoundaryRandomDraw, boundary_has_event_ingress, boundary_record_system_due,
    boundary_system_due,
};
use state::{
    CommitmentDomains, CurrentDomainRecordVersion, EvidenceTimeIndex, InitialRecordIndex,
    JournalCommitmentRoots, RuntimeCommitmentCache, RuntimeCommitmentRootUpdates, RuntimeCounters,
    RuntimeCurrentState, RuntimeDomainCommitmentRoots, RuntimeEvidence, RuntimeMetadata,
    RuntimeScheduler, RuntimeState,
};
use transactions::{
    BoundaryTransactionCheckpoint, ClockTransactionCheckpoint, CommandTransactionCheckpoint,
    IngressTransactionCheckpoint, RejectionTransactionCheckpoint,
    ScheduledBatchTransactionCheckpoint,
};
use validation::{
    RuntimeValidationContext, claim_counter, core_world_entity_exists,
    has_unqueued_command_history, proposal_entity_exists, proposal_entity_identity_exists,
    runtime_current_entity_exists, runtime_entity_exists,
    runtime_entity_exists_with_record_overlay, runtime_entity_identity_exists,
    runtime_has_unqueued_command_history, snapshot_entity_exists_in_history,
    validate_directives_with_context, validate_domain_dependents_with_records,
    validate_run_configuration_entities, validate_runtime_cause,
    validate_runtime_domain_dependents, validate_snapshot,
};

pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Format 9 stores generic knowledge as record bodies, each once, and holder
/// entries with stored local IDs and each holder's next local ID (format 8
/// stored one record per holder). Older snapshots, journals, and
/// sub-contract versions are rejected before any mutable runtime state is
/// constructed.
pub const SNAPSHOT_FORMAT_VERSION: u32 = 9;
/// Version of the authoritative revision commitment.
pub const STATE_REVISION_FORMAT_VERSION: u32 = 3;
/// Version of persisted monotonic boundary-admission cursors.
pub const ADMISSION_CURSOR_FORMAT_VERSION: u32 = 3;
/// Version of the domain-separated checkpoint commitment contract.
///
/// Format 6 commits to generic knowledge through the chunked ledger root
/// (`canwu.commitment.knowledge.v3`): a leaf hash per holder entry over its
/// local ID, global ID, body digest, and relations; a root per chunk of 256
/// local IDs; a root per holder over its next local ID and chunk roots; and a
/// root over every holder. A publication or a retirement rehashes only the
/// chunks it touches and the holder roots. A boundary record's hash covers
/// its knowledge changes with each body as its ID and digest.
///
/// Format 7 commits to decision state through `canwu.commitment.decisions.v3`,
/// which adds the latest boundary's decision admission batch (the tickets its
/// admitted `Open`s created) to the controllers, hot-history root, and
/// archive receipt root.
///
/// Format 8 commits to decision state through `canwu.commitment.decisions.v4`,
/// whose tickets' options carry a per-ticket bias.
///
/// Format 9 commits to decision state through `canwu.commitment.decisions.v5`,
/// whose tickets may carry a custody address
/// ([`DecisionTicket::custody_addressed`]). Format 8 is refused.
pub const COMMITMENT_FORMAT_VERSION: u32 = 9;
/// Maximum nested depth of the compatibility synchronous event-reactor path.
///
/// New plugin mechanics should use phased boundary systems instead of relying
/// on recursively emitted immediate events.
pub const MAX_SYNCHRONOUS_REACTION_DEPTH: usize = 32;
const CORE_STATE_NAMESPACE: &str = "canwu.core";
const MAX_DOMAIN_RECORD_QUERY_LIMIT: usize = 10_000;
const GENESIS_BOUNDARY_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

fn fresh_authority_root_seed(root_seed: u64, run_manifest_hash: &str) -> Result<u64, CanwuError> {
    let digest =
        hashing::canonical_hash("canwu.authority-root.v1", &(root_seed, run_manifest_hash))?;
    u64::from_str_radix(&digest[..16], 16)
        .map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidAuthority,
                format!("invalid authority root derivation: {error}"),
            )
        })
        .and_then(|seed| {
            (seed != 0).then_some(seed).ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "the derived authority root cannot be zero",
                )
            })
        })
}

fn reject_unknown_current_fields(
    input: &Value,
    encoded: &Value,
    path: &str,
) -> Result<(), CanwuError> {
    match (input, encoded) {
        (Value::Object(input), Value::Object(encoded)) => {
            for (key, value) in input {
                let field_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                let Some(expected) = encoded.get(key) else {
                    return Err(invalid_snapshot_error(format!(
                        "format 9 wire contains unknown field `{field_path}`"
                    )));
                };
                reject_unknown_current_fields(value, expected, &field_path)?;
            }
        }
        (Value::Array(input), Value::Array(encoded)) => {
            if input.len() != encoded.len() {
                return Err(invalid_snapshot_error(format!(
                    "format 9 wire array `{path}` changed shape during decoding"
                )));
            }
            for (index, (value, expected)) in input.iter().zip(encoded).enumerate() {
                reject_unknown_current_fields(value, expected, &format!("{path}[{index}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn deserialize_current_json<T>(json: &str, label: &str) -> Result<T, CanwuError>
where
    T: for<'de> Deserialize<'de> + Serialize,
{
    deserialize_current_json_watched(json, label, &RestoreCancel::never())
}

/// [`deserialize_current_json`], checking `cancel` between its steps.
fn deserialize_current_json_watched<T>(
    json: &str,
    label: &str,
    cancel: &RestoreCancel<'_>,
) -> Result<T, CanwuError>
where
    T: for<'de> Deserialize<'de> + Serialize,
{
    let input: Value = serde_json::from_str(json).map_err(|error| {
        invalid_snapshot_error(format!("could not parse format 9 {label}: {error}"))
    })?;
    restore_stages::ended("json: parse to a value tree");
    let decoded = deserialize_current_value(&input, label, cancel);
    drop(input);
    restore_stages::ended("json: free the value tree");
    decoded
}

fn deserialize_current_value<T>(
    input: &Value,
    label: &str,
    cancel: &RestoreCancel<'_>,
) -> Result<T, CanwuError>
where
    T: for<'de> Deserialize<'de> + Serialize,
{
    cancel.check()?;
    // Decoding borrows the parsed tree instead of consuming a copy of it.
    let decoded = T::deserialize(input).map_err(|error| {
        invalid_snapshot_error(format!("could not deserialize format 9 {label}: {error}"))
    })?;
    restore_stages::ended("json: decode the type");
    cancel.check()?;
    // The walk answers the unknown-field comparison without building the
    // re-encoded tree; only an input it cannot pass is compared in full, so
    // the refusal and its message are the comparison's.
    if !known_fields::input_fields_are_known(&decoded, input) {
        let encoded = serde_json::to_value(&decoded).map_err(|error| {
            invalid_snapshot_error(format!("could not re-encode format 9 {label}: {error}"))
        })?;
        reject_unknown_current_fields(input, &encoded, "")?;
    }
    restore_stages::ended("json: check for unknown fields");
    Ok(decoded)
}

fn deserialize_current_snapshot_json(json: &str) -> Result<SimulationSnapshot, CanwuError> {
    let input: Value = serde_json::from_str(json).map_err(|error| {
        invalid_snapshot_error(format!("could not parse format 9 snapshot: {error}"))
    })?;
    let engine_version = input.get("engine_version").and_then(Value::as_str);
    let snapshot_format_version = input.get("snapshot_format_version").and_then(Value::as_u64);
    if engine_version != Some(ENGINE_VERSION)
        || snapshot_format_version != Some(u64::from(SNAPSHOT_FORMAT_VERSION))
    {
        return Err(CanwuError::new(
            ErrorCode::UnsupportedSnapshotVersion,
            format!(
                "the JSON snapshot loader accepts only engine {ENGINE_VERSION} format {SNAPSHOT_FORMAT_VERSION}; pre-8 formats are not supported"
            ),
        ));
    }
    deserialize_current_value(&input, "snapshot", &RestoreCancel::never())
}

fn validate_current_snapshot_contract(
    snapshot: &SimulationSnapshot,
    cancel: &RestoreCancel<'_>,
) -> Result<(), CanwuError> {
    if snapshot.commitment_format_version != COMMITMENT_FORMAT_VERSION
        || snapshot.revision_format_version != STATE_REVISION_FORMAT_VERSION
        || snapshot.replay_revision_format_version != STATE_REVISION_FORMAT_VERSION
        || snapshot.admission_cursor_format_version != ADMISSION_CURSOR_FORMAT_VERSION
        || snapshot.authority_root_seed == 0
        || snapshot.legacy_rng.is_some()
    {
        return Err(invalid_snapshot_error(
            "format 9 snapshots must use the current commitment, revision, admission, and authority contracts",
        ));
    }
    let Some(run_manifest @ RunManifest::Declared { .. }) = snapshot.run_manifest.as_ref() else {
        return Err(invalid_snapshot_error(
            "format 9 snapshots require a declared run manifest",
        ));
    };
    let Some(initial_scenario) = snapshot.initial_scenario.as_ref() else {
        return Err(invalid_snapshot_error(
            "format 9 snapshots must retain their canonical initial scenario",
        ));
    };
    if matches!(
        snapshot.run_configuration,
        Some(
            RunConfigurationSnapshot::LegacyUnspecified | RunConfigurationSnapshot::ManifestOnlyV1
        )
    ) {
        return Err(invalid_snapshot_error(
            "format 9 snapshots cannot use legacy or manifest-only run configuration provenance",
        ));
    }
    manifest::validate(run_manifest, Some(initial_scenario), cancel)?;
    let expected_manifest_hash = manifest::hash(run_manifest)?;
    if snapshot.run_manifest_hash != expected_manifest_hash {
        return Err(invalid_snapshot_error(
            "format 9 snapshot run manifest hash is inconsistent",
        ));
    }
    let run_configuration = snapshot
        .run_configuration
        .as_ref()
        .ok_or_else(|| invalid_snapshot_error("format 9 snapshots require run configuration"))?;
    let (_, authority_manifest_hash) =
        authoritative_run_identity(run_manifest, &expected_manifest_hash, run_configuration)?;
    let expected_authority_root =
        fresh_authority_root_seed(snapshot.root_seed, &authority_manifest_hash)?;
    if snapshot.authority_root_seed != expected_authority_root {
        return Err(invalid_snapshot_error(
            "format 9 snapshot authority root is not bound to its run identity",
        ));
    }
    Ok(())
}

/// One deterministic trusted-host page of records from an authoritative read cut.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DomainRecordPage {
    pub kind: DomainRecordKind,
    pub revision: u64,
    pub records: Vec<DomainRecord>,
    pub next: Option<DomainRecordRef>,
}

fn validate_domain_record_page_request(
    kind: &DomainRecordKind,
    after: Option<&DomainRecordRef>,
    limit: usize,
) -> Result<(), CanwuError> {
    if limit == 0 || limit > MAX_DOMAIN_RECORD_QUERY_LIMIT {
        return Err(CanwuError::new(
            ErrorCode::ValueOutOfRange,
            format!(
                "domain-record query limit must be between 1 and {MAX_DOMAIN_RECORD_QUERY_LIMIT}"
            ),
        ));
    }
    if after.is_some_and(|cursor| cursor.kind != *kind) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPayload,
            "domain-record page cursor has the wrong kind",
        ));
    }
    Ok(())
}

fn domain_record_candidates(
    records: &impl records::DomainRecordRead,
    kind: &DomainRecordKind,
    after: Option<&DomainRecordRef>,
    limit: usize,
) -> BTreeMap<DomainRecordRef, DomainRecord> {
    let (lower, excluded) = after.map_or_else(
        || {
            (
                DomainRecordRef {
                    kind: kind.clone(),
                    id: String::new(),
                },
                false,
            )
        },
        |cursor| (cursor.clone(), true),
    );
    records
        .range_from(lower, excluded)
        .take_while(|(reference, _)| reference.kind == *kind)
        .take(limit)
        .map(|(reference, record)| (reference.clone(), record.clone()))
        .collect()
}

/// Resolves an exact version body from retained evidence or, for the current
/// version, from the live record, which stays available after its
/// establishing boundary is sealed.
fn retained_domain_record_version(
    state: &RuntimeState,
    reference: &DomainRecordVersionRef,
) -> Option<DomainRecord> {
    if reference.version == 0 {
        return None;
    }
    retained_domain_record_version_body(state, reference)
        .or_else(|| live_current_domain_record_version(state, reference).map(|(record, _)| record))
        .cloned()
}

/// Returns the live record and its provenance entry while `reference` names
/// the record's current version. Both stay authoritative after the version's
/// establishing boundary is sealed.
fn live_current_domain_record_version<'a>(
    state: &'a RuntimeState,
    reference: &DomainRecordVersionRef,
) -> Option<(&'a DomainRecord, &'a CurrentDomainRecordVersion)> {
    let record = state.current.domain_records.get(&reference.record)?;
    let current = state
        .metadata
        .current_domain_record_versions
        .get(&reference.record)?;
    (record.version == reference.version && current.version == *reference)
        .then_some((record, current))
}

fn retained_domain_record_version_body<'a>(
    state: &'a RuntimeState,
    reference: &DomainRecordVersionRef,
) -> Option<&'a DomainRecord> {
    match reference.established_by {
        DomainRecordVersionSource::InitialScenario => state
            .metadata
            .initial_scenario
            .as_ref()?
            .domain_records
            .get(
                *state
                    .metadata
                    .initial_domain_record_indexes
                    .get(&reference.record)?,
            )
            .filter(|record| record.version == reference.version),
        DomainRecordVersionSource::BoundaryChange {
            boundary,
            change_index,
        } => state
            .evidence
            .retained_boundary(boundary)
            .and_then(|record| {
                record
                    .record_changes
                    .get(usize::try_from(change_index).ok()?)
            })
            .map(|change| change.current.as_ref())
            .filter(|record| {
                record.reference == reference.record && record.version == reference.version
            })
            .or_else(|| {
                state
                    .evidence
                    .pinned
                    .record_versions
                    .get(reference)
                    .map(std::sync::Arc::as_ref)
            }),
    }
}

fn current_domain_record_version(
    state: &RuntimeState,
    reference: &DomainRecordRef,
) -> Result<Option<DomainRecordVersionRef>, CanwuError> {
    let Some(record) = state.current.domain_records.get(reference) else {
        return Ok(None);
    };
    let Some(current) = state.metadata.current_domain_record_versions.get(reference) else {
        return Err(CanwuError::new(
            ErrorCode::InvalidSnapshot,
            "current domain-record provenance index is missing a live record",
        ));
    };
    if current.version.version != record.version {
        return Err(CanwuError::new(
            ErrorCode::InvalidSnapshot,
            "current domain-record provenance index disagrees with live state",
        ));
    }
    Ok(Some(current.version.clone()))
}

/// Whether a directive, or one it schedules, enqueues plugin ingress.
pub(super) fn schedules_plugin_ingress(directive: &SystemDirective) -> bool {
    match directive {
        SystemDirective::EnqueuePluginIngress { .. } => true,
        SystemDirective::Schedule { directive, .. } => schedules_plugin_ingress(directive),
        SystemDirective::SetComponent { .. } | SystemDirective::Emit { .. } => false,
    }
}

fn build_current_domain_record_versions(
    initial_scenario: Option<&Scenario>,
    initial_time: SimTime,
    boundaries: &[BoundaryRecord],
    current_records: &[DomainRecord],
) -> Result<PersistentOrdMap<Arc<DomainRecordRef>, Arc<CurrentDomainRecordVersion>>, CanwuError> {
    let mut versions = initial_scenario
        .into_iter()
        .flat_map(|scenario| scenario.domain_records.iter())
        .map(|record| {
            (
                record.reference.clone(),
                CurrentDomainRecordVersion {
                    version: DomainRecordVersionRef {
                        record: record.reference.clone(),
                        version: record.version,
                        established_by: DomainRecordVersionSource::InitialScenario,
                    },
                    established_at: initial_time,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    for boundary in boundaries {
        for (change_index, change) in boundary.record_changes.iter().enumerate() {
            let change_index = u64::try_from(change_index).map_err(|_| {
                CanwuError::new(
                    ErrorCode::IdentifierExhausted,
                    "domain-record change index exceeds the persistent identifier space",
                )
            })?;
            versions.insert(
                change.current.reference.clone(),
                CurrentDomainRecordVersion {
                    version: DomainRecordVersionRef {
                        record: change.current.reference.clone(),
                        version: change.current.version,
                        established_by: DomainRecordVersionSource::BoundaryChange {
                            boundary: boundary.id,
                            change_index,
                        },
                    },
                    established_at: boundary.at,
                },
            );
        }
    }
    let current_references = current_records
        .iter()
        .map(|record| record.reference.clone())
        .collect::<BTreeSet<_>>();
    for record in current_records {
        let Some(current) = versions.get(&record.reference) else {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "current domain-record state has no exact provenance index entry",
            ));
        };
        if current.version.version != record.version {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "current domain-record provenance index disagrees with snapshot state",
            ));
        }
    }
    versions.retain(|reference, _| current_references.contains(reference));
    Ok(versions
        .into_iter()
        .map(|(reference, version)| (Arc::new(reference), Arc::new(version)))
        .collect())
}

/// Returns when evidence became authoritative, as an unsealed run answers.
///
/// A retained record answers from itself. A sealed ordinal record (event,
/// command, attempt, ingress, boundary, or draw) answers from the sealed time
/// index. A domain-record version answers with the time of the boundary that
/// established it, or the run's initial time, whenever the runtime knows the
/// version exists. Whether a sealed version that is not current is still
/// known depends on what the continuation closure keeps, so rules that must
/// replay exactly use `SimulationView::replay_stable_domain_record_version`
/// instead.
fn retained_evidence_time(state: &RuntimeState, reference: &EvidenceRef) -> Option<SimTime> {
    let retained = match reference {
        EvidenceRef::Command(id) => state
            .evidence
            .retained_command(*id)
            .map(|record| record.accepted_at),
        EvidenceRef::CommandAttempt(id) => state
            .evidence
            .retained_command_attempt(*id)
            .map(|record| record.at),
        EvidenceRef::Event(id) => state
            .evidence
            .retained_event(*id)
            .map(|record| record.timestamp),
        EvidenceRef::Ingress(id) => state
            .evidence
            .retained_ingress(*id)
            .map(|record| record.issued_at),
        EvidenceRef::Boundary(id) => state
            .evidence
            .retained_boundary(*id)
            .map(|record| record.at),
        EvidenceRef::RandomDraw(id) => state
            .evidence
            .retained_random_draw(*id)
            .map(|record| record.at),
        EvidenceRef::DomainRecordVersion(version) => {
            if validation::resolve_evidence_reference(
                &validation::RuntimeValidationContext::new(state),
                reference,
            ) == validation::EvidenceAvailability::Missing
            {
                return None;
            }
            return match version.established_by {
                DomainRecordVersionSource::InitialScenario => Some(state.scheduler.initial_time),
                DomainRecordVersionSource::BoundaryChange { boundary, .. } => {
                    live_current_domain_record_version(state, version)
                        .map(|(_, current)| current.established_at)
                        .or_else(|| retained_evidence_time(state, &EvidenceRef::Boundary(boundary)))
                }
            };
        }
    };
    retained.or_else(|| {
        state
            .evidence
            .sealed_times
            .sealed_time(reference, &state.evidence.archived)
    })
}

pub use error::{CanwuError, ErrorCode};
pub use hashing::CommitmentRoots;

use ingress::CommandAdmission;
pub use ingress::{
    Command, CommandAttemptOutcome, CommandAttemptRecord, CommandAuthority, CommandContext,
    CommandEnvelope, CommandIngress, CommandOutcome, CommandReceipt, CommandRecord,
    CommandRejection, CommandRequest, DecisionOrigin, Issuer,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[repr(u8)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryPhase {
    EventIngress = 1,
    BoundarySnapshot = 2,
    DerivedFieldSolve = 3,
    PerceptionAndAttentionRefresh = 4,
    DecisionAndAcceptedEffectIntake = 5,
    ReservationAndAllocation = 6,
    DomainDeltaProposal = 7,
    InvariantValidation = 8,
    AtomicDomainCommit = 9,
    HistoricalCandidateEvaluation = 10,
    ConditionalTransitionCommit = 11,
    StrategicAggregation = 12,
    PerspectiveAndReportMaterialization = 13,
    SaveReplayAndDiagnosticHashing = 14,
}

impl BoundaryPhase {
    pub const ALL: [Self; 14] = [
        Self::EventIngress,
        Self::BoundarySnapshot,
        Self::DerivedFieldSolve,
        Self::PerceptionAndAttentionRefresh,
        Self::DecisionAndAcceptedEffectIntake,
        Self::ReservationAndAllocation,
        Self::DomainDeltaProposal,
        Self::InvariantValidation,
        Self::AtomicDomainCommit,
        Self::HistoricalCandidateEvaluation,
        Self::ConditionalTransitionCommit,
        Self::StrategicAggregation,
        Self::PerspectiveAndReportMaterialization,
        Self::SaveReplayAndDiagnosticHashing,
    ];
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemCadence {
    EventDriven,
    SubDaily,
    Daily,
    Monthly,
    Seasonal,
    Annual,
    EraScheduled,
}

/// The longest calendar key, in bytes, that a [`CalendarMark`] or a
/// [`BoundarySystemContract::calendar`] may carry.
pub const MAX_CALENDAR_KEY_BYTES: usize = 64;

/// A host calendar's mark on a calendar boundary: the boundary is a
/// `cadence` boundary (a month start, a term start, a year start) of the
/// host-defined calendar `calendar`.
///
/// The engine keeps no calendar: the host names its calendars and computes
/// when each one's periods start, and schedules a marked boundary with
/// `schedule_calendar_marks`. A boundary system registered with a calendar
/// key ([`BoundarySystemContract::calendar`]) is due only in a boundary that
/// carries its own `(cadence, calendar)` mark; a system without a key is due
/// in every boundary of its cadence, whichever calendars marked it. The
/// marks of the boundary being settled are readable with
/// [`SimulationView::calendar_marks`], and those of other boundaries on the
/// boundary ledger ([`BoundarySummary::calendar_marks`]).
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct CalendarMark {
    /// A scheduled cadence, never `EventDriven`.
    pub cadence: SystemCadence,
    /// The host's key for the calendar: non-empty, without surrounding
    /// whitespace or control characters, and at most
    /// [`MAX_CALENDAR_KEY_BYTES`] bytes.
    pub calendar: String,
}

impl CalendarMark {
    #[must_use]
    pub fn new(cadence: SystemCadence, calendar: impl Into<String>) -> Self {
        Self {
            cadence,
            calendar: calendar.into(),
        }
    }
}

/// Whether `key` is a canonical calendar key: non-empty, without
/// surrounding whitespace or control characters, and at most
/// [`MAX_CALENDAR_KEY_BYTES`] bytes.
fn calendar_key_is_canonical(key: &str) -> bool {
    !key.trim().is_empty()
        && key == key.trim()
        && key.len() <= MAX_CALENDAR_KEY_BYTES
        && !key.chars().any(char::is_control)
}

/// Whether the cadences and calendar marks of a calendar ingress record or a
/// boundary are canonical: cadences strictly ascending and scheduled, marks
/// strictly ascending with canonical keys, and each mark's cadence among the
/// cadences. A calendar ingress record also needs at least one cadence.
fn calendar_marks_are_canonical(cadences: &[SystemCadence], marks: &[CalendarMark]) -> bool {
    !cadences.contains(&SystemCadence::EventDriven)
        && cadences.windows(2).all(|pair| pair[0] < pair[1])
        && marks.windows(2).all(|pair| pair[0] < pair[1])
        && marks.iter().all(|mark| {
            calendar_key_is_canonical(&mark.calendar) && cadences.contains(&mark.cadence)
        })
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StateVisibility {
    SameBoundary,
    NextBoundary,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct StateKey {
    pub namespace: String,
    pub name: String,
}

impl StateKey {
    #[must_use]
    pub fn new(namespace: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            name: name.into(),
        }
    }

    /// Core legacy person records. A phase-7 boundary system that declares
    /// this key as a write may propose `BoundaryDirective::CreatePerson`.
    #[must_use]
    pub fn core_people() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "people")
    }

    /// Core person life and custody state. A phase-7 or phase-10 boundary
    /// system that declares this key as a write may propose
    /// `BoundaryDirective::SetPersonAvailability`.
    #[must_use]
    pub fn core_person_availability() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "person_availability")
    }

    #[must_use]
    pub fn core_governments() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "governments")
    }

    #[must_use]
    pub fn core_territories() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "territories")
    }

    #[must_use]
    pub fn core_routes() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "routes")
    }

    #[must_use]
    pub fn core_armies() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "armies")
    }

    #[must_use]
    pub fn core_knowledge() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "knowledge")
    }

    #[must_use]
    pub fn core_commands() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "commands")
    }

    #[must_use]
    pub fn core_events() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "events")
    }

    #[must_use]
    pub fn core_ingress() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "ingress")
    }

    /// Current decision controllers, tickets, and request outcomes.
    #[must_use]
    pub fn core_decisions() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "decisions")
    }

    /// Administrative read access to current plugin-owned domain records.
    #[must_use]
    pub fn core_domain_records() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "domain_records")
    }

    /// Retained or archived boundary and random-draw evidence identities.
    #[must_use]
    pub fn core_evidence() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "evidence")
    }

    /// Pending transition manifests and the transition audits of the current
    /// boundary. A phase-7, phase-10, or phase-12 boundary system that
    /// declares this key as a write may propose
    /// `BoundaryDirective::RegisterTransitionManifest`; a phase-10 system that
    /// declares it may propose `BoundaryDirective::StageTransitionWrite`.
    /// Reading manifests or audits requires declaring it as a read, and a
    /// reader sees only those its plugin coordinates or participates in.
    #[must_use]
    pub fn core_transitions() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "transitions")
    }

    /// The settled, settling, and queued boundaries of a window of simulated
    /// time, read through [`SimulationView::boundaries_between`]. Only phased boundary
    /// systems may declare it: it names other plugins' queued work, so plugin
    /// commands and synchronous event-driven systems are refused at
    /// registration, as for [`Self::core_ingress`].
    #[must_use]
    pub fn core_boundary_schedule() -> Self {
        Self::new(CORE_STATE_NAMESPACE, "boundary_schedule")
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SystemContract {
    pub name: String,
    pub phase: BoundaryPhase,
    pub cadence: SystemCadence,
    pub reads: Vec<StateKey>,
    pub writes: Vec<StateKey>,
    pub visibility: StateVisibility,
}

impl SystemContract {
    #[must_use]
    pub fn event_driven(name: impl Into<String>, phase: BoundaryPhase) -> Self {
        Self {
            name: name.into(),
            phase,
            cadence: SystemCadence::EventDriven,
            reads: Vec::new(),
            writes: Vec::new(),
            visibility: StateVisibility::SameBoundary,
        }
    }
}

use scenario::{
    CommittedScenario, base_schema, canonicalize_scenario, require_plugin_aware_initial_records,
    validate_scenario, validate_strict_id_order,
};
pub use scenario::{DemoIds, Scenario, demo_scenario};

use plugins::PluginComponentKey;
pub use plugins::{
    KnowledgeReservedPlugin, PLUGIN_DESCRIPTOR_FORMAT_VERSION, PayloadProperty, PayloadSchema,
    PayloadValueType, PluginActionDescriptor, PluginActivationContext, PluginCommandHandler,
    PluginComponentRecord, PluginDescriptor, PluginRegistrar, PluginRegistry, SimulationPlugin,
    SimulationSystemHandler, SystemDirective,
};

pub use view::SimulationView;
use view::SimulationViewState;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum BoundaryWriteStage {
    Ordinary,
    Transition,
    Aggregation,
    Perspective,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum DomainRecordCommitStage {
    Maintenance,
    Ordinary,
    Transition,
    Aggregation,
    Perspective,
    Deferred,
}

impl DomainRecordCommitStage {
    const ALL: [Self; 6] = [
        Self::Maintenance,
        Self::Ordinary,
        Self::Transition,
        Self::Aggregation,
        Self::Perspective,
        Self::Deferred,
    ];

    const fn ordinal(self) -> u8 {
        match self {
            Self::Maintenance => 1,
            Self::Ordinary => 2,
            Self::Transition => 3,
            Self::Aggregation => 4,
            Self::Perspective => 5,
            Self::Deferred => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct DomainHistoryCut {
    boundary: usize,
    stage: u8,
}

impl DomainHistoryCut {
    const GENESIS: Self = Self {
        boundary: 0,
        stage: 0,
    };

    const fn after_boundaries(boundary: usize) -> Self {
        Self { boundary, stage: 6 }
    }

    const fn after_stage(boundary: usize, stage: DomainRecordCommitStage) -> Self {
        Self {
            boundary,
            stage: stage.ordinal(),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct BoundaryDomainEntityCuts {
    changes: BTreeMap<DomainRecordRef, Vec<DomainEntityStageChange>>,
}

impl BoundaryDomainEntityCuts {
    fn record(&mut self, stage: DomainRecordCommitStage, change: &DomainRecordChange) {
        let previous_live = change
            .previous
            .as_deref()
            .is_some_and(domain_record_is_live_entity);
        let current_live = domain_record_is_live_entity(&change.current);
        if previous_live != current_live {
            self.changes
                .entry(change.current.reference.clone())
                .or_default()
                .push(DomainEntityStageChange {
                    stage,
                    plugin: change.plugin.clone(),
                    system: change.system.clone(),
                    previous_live,
                    current_live,
                });
        }
    }

    fn is_live(
        &self,
        final_records: &BTreeMap<DomainRecordRef, DomainRecord>,
        reference: &DomainRecordRef,
        stage: Option<DomainRecordCommitStage>,
    ) -> bool {
        let mut live = final_records
            .get(reference)
            .is_some_and(domain_record_is_live_entity);
        if let Some(changes) = self.changes.get(reference) {
            for change in changes.iter().rev() {
                if stage.is_some_and(|stage| change.stage <= stage) {
                    break;
                }
                live = change.previous_live;
            }
        }
        live
    }

    fn is_live_for_proposal(
        &self,
        final_records: &BTreeMap<DomainRecordRef, DomainRecord>,
        reference: &DomainRecordRef,
        phase: BoundaryPhase,
        commit_stage: DomainRecordCommitStage,
        plugin: &str,
        system: &str,
    ) -> bool {
        let visible_after = match phase {
            BoundaryPhase::DomainDeltaProposal => None,
            BoundaryPhase::HistoricalCandidateEvaluation => Some(DomainRecordCommitStage::Ordinary),
            BoundaryPhase::StrategicAggregation => Some(DomainRecordCommitStage::Transition),
            BoundaryPhase::PerspectiveAndReportMaterialization => {
                Some(DomainRecordCommitStage::Aggregation)
            }
            BoundaryPhase::EventIngress
            | BoundaryPhase::BoundarySnapshot
            | BoundaryPhase::DerivedFieldSolve
            | BoundaryPhase::PerceptionAndAttentionRefresh
            | BoundaryPhase::DecisionAndAcceptedEffectIntake
            | BoundaryPhase::ReservationAndAllocation
            | BoundaryPhase::InvariantValidation
            | BoundaryPhase::AtomicDomainCommit
            | BoundaryPhase::ConditionalTransitionCommit
            | BoundaryPhase::SaveReplayAndDiagnosticHashing => return false,
        };
        let before_proposal = self.is_live(final_records, reference, visible_after);
        self.changes
            .get(reference)
            .and_then(|changes| {
                changes.iter().find(|change| {
                    change.stage == commit_stage
                        && change.plugin == plugin
                        && change.system == system
                })
            })
            .map_or(before_proposal, |change| change.current_live)
    }

    fn identity_exists_for_proposal(
        &self,
        final_records: &BTreeMap<DomainRecordRef, DomainRecord>,
        reference: &DomainRecordRef,
        phase: BoundaryPhase,
        commit_stage: DomainRecordCommitStage,
        plugin: &str,
        system: &str,
    ) -> bool {
        if !final_records.contains_key(reference) {
            return false;
        }
        let visible_after = match phase {
            BoundaryPhase::DomainDeltaProposal => None,
            BoundaryPhase::HistoricalCandidateEvaluation => Some(DomainRecordCommitStage::Ordinary),
            BoundaryPhase::StrategicAggregation => Some(DomainRecordCommitStage::Transition),
            BoundaryPhase::PerspectiveAndReportMaterialization => {
                Some(DomainRecordCommitStage::Aggregation)
            }
            BoundaryPhase::EventIngress
            | BoundaryPhase::BoundarySnapshot
            | BoundaryPhase::DerivedFieldSolve
            | BoundaryPhase::PerceptionAndAttentionRefresh
            | BoundaryPhase::DecisionAndAcceptedEffectIntake
            | BoundaryPhase::ReservationAndAllocation
            | BoundaryPhase::InvariantValidation
            | BoundaryPhase::AtomicDomainCommit
            | BoundaryPhase::ConditionalTransitionCommit
            | BoundaryPhase::SaveReplayAndDiagnosticHashing => return false,
        };
        self.changes
            .get(reference)
            .and_then(|changes| {
                changes
                    .iter()
                    .find(|change| !change.previous_live && change.current_live)
            })
            .is_none_or(|creation| {
                visible_after.is_some_and(|stage| creation.stage <= stage)
                    || (creation.stage == commit_stage
                        && creation.plugin == plugin
                        && creation.system == system)
            })
    }
}

#[derive(Clone, Debug)]
struct DomainEntityStageChange {
    stage: DomainRecordCommitStage,
    plugin: String,
    system: String,
    previous_live: bool,
    current_live: bool,
}

#[derive(Clone, Debug)]
struct DomainRecordHistory {
    lifetimes: BTreeMap<DomainRecordRef, DomainEntityLifetime>,
}

impl DomainRecordHistory {
    fn from_initial_records(records: &BTreeMap<DomainRecordRef, DomainRecord>) -> Self {
        let lifetimes = records
            .values()
            .filter(|record| record.class == DomainRecordClass::Entity)
            .map(|record| {
                (
                    record.reference.clone(),
                    DomainEntityLifetime {
                        created_at: DomainHistoryCut::GENESIS,
                        deleted_at: record.is_deleted().then_some(DomainHistoryCut::GENESIS),
                    },
                )
            })
            .collect();
        Self { lifetimes }
    }

    fn apply_boundary(
        &mut self,
        boundary: usize,
        cuts: &BoundaryDomainEntityCuts,
    ) -> Result<(), CanwuError> {
        for (reference, changes) in &cuts.changes {
            for change in changes {
                let cut = DomainHistoryCut::after_stage(boundary, change.stage);
                match (change.previous_live, change.current_live) {
                    (false, true) => {
                        if self
                            .lifetimes
                            .insert(
                                reference.clone(),
                                DomainEntityLifetime {
                                    created_at: cut,
                                    deleted_at: None,
                                },
                            )
                            .is_some()
                        {
                            return invalid_snapshot(
                                "domain entity history recreates an existing stable identity",
                            );
                        }
                    }
                    (true, false) => {
                        let Some(lifetime) = self.lifetimes.get_mut(reference) else {
                            return invalid_snapshot(
                                "domain entity history deletes an identity before creation",
                            );
                        };
                        if lifetime.deleted_at.replace(cut).is_some() {
                            return invalid_snapshot(
                                "domain entity history deletes the same identity more than once",
                            );
                        }
                    }
                    (false, false) | (true, true) => {}
                }
            }
        }
        Ok(())
    }

    fn is_live(&self, reference: &DomainRecordRef, cut: DomainHistoryCut) -> bool {
        self.lifetimes.get(reference).is_some_and(|lifetime| {
            lifetime.created_at <= cut && lifetime.deleted_at.is_none_or(|deleted| cut < deleted)
        })
    }

    fn exists(&self, reference: &DomainRecordRef, cut: DomainHistoryCut) -> bool {
        self.lifetimes
            .get(reference)
            .is_some_and(|lifetime| lifetime.created_at <= cut)
    }

    fn before_time(snapshot: &SimulationSnapshot, at: SimTime) -> DomainHistoryCut {
        let count = snapshot
            .boundaries
            .partition_point(|boundary| boundary.at < at);
        DomainHistoryCut::after_boundaries(count)
    }
}

#[derive(Clone, Copy, Debug)]
struct DomainEntityLifetime {
    created_at: DomainHistoryCut,
    deleted_at: Option<DomainHistoryCut>,
}

fn domain_record_is_live_entity(record: &DomainRecord) -> bool {
    record.class == DomainRecordClass::Entity && !record.is_deleted()
}

const fn boundary_write_stage(phase: BoundaryPhase) -> Option<BoundaryWriteStage> {
    match phase {
        BoundaryPhase::DomainDeltaProposal => Some(BoundaryWriteStage::Ordinary),
        BoundaryPhase::HistoricalCandidateEvaluation => Some(BoundaryWriteStage::Transition),
        BoundaryPhase::StrategicAggregation => Some(BoundaryWriteStage::Aggregation),
        BoundaryPhase::PerspectiveAndReportMaterialization => Some(BoundaryWriteStage::Perspective),
        BoundaryPhase::EventIngress
        | BoundaryPhase::BoundarySnapshot
        | BoundaryPhase::DerivedFieldSolve
        | BoundaryPhase::PerceptionAndAttentionRefresh
        | BoundaryPhase::DecisionAndAcceptedEffectIntake
        | BoundaryPhase::ReservationAndAllocation
        | BoundaryPhase::InvariantValidation
        | BoundaryPhase::AtomicDomainCommit
        | BoundaryPhase::ConditionalTransitionCommit
        | BoundaryPhase::SaveReplayAndDiagnosticHashing => None,
    }
}

const fn domain_record_commit_stage(
    phase: BoundaryPhase,
    visibility: StateVisibility,
) -> Option<DomainRecordCommitStage> {
    let stage = match phase {
        BoundaryPhase::DomainDeltaProposal => DomainRecordCommitStage::Ordinary,
        BoundaryPhase::HistoricalCandidateEvaluation => DomainRecordCommitStage::Transition,
        BoundaryPhase::StrategicAggregation => DomainRecordCommitStage::Aggregation,
        BoundaryPhase::PerspectiveAndReportMaterialization => DomainRecordCommitStage::Perspective,
        BoundaryPhase::EventIngress
        | BoundaryPhase::BoundarySnapshot
        | BoundaryPhase::DerivedFieldSolve
        | BoundaryPhase::PerceptionAndAttentionRefresh
        | BoundaryPhase::DecisionAndAcceptedEffectIntake
        | BoundaryPhase::ReservationAndAllocation
        | BoundaryPhase::InvariantValidation
        | BoundaryPhase::AtomicDomainCommit
        | BoundaryPhase::ConditionalTransitionCommit
        | BoundaryPhase::SaveReplayAndDiagnosticHashing => return None,
    };
    Some(match visibility {
        StateVisibility::SameBoundary => stage,
        StateVisibility::NextBoundary => DomainRecordCommitStage::Deferred,
    })
}

fn validate_type_schema(schema: &TypeSchema) -> Result<(), CanwuError> {
    if schema.type_name.trim().is_empty() || schema.type_name != schema.type_name.trim() {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin schema type name must be non-empty and have no surrounding whitespace",
        ));
    }
    let mut field_names = BTreeSet::new();
    for field in &schema.fields {
        if field.name.trim().is_empty()
            || field.name != field.name.trim()
            || field.value_type.trim().is_empty()
            || field.value_type != field.value_type.trim()
            || field
                .reference_type
                .as_ref()
                .is_some_and(|value| value.trim().is_empty() || value != value.trim())
            || !field_names.insert(&field.name)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!("schema {} contains an invalid field", schema.type_name),
            ));
        }
    }
    Ok(())
}

use scheduling::{ScheduleKey, ScheduledAction, ScheduledRecord};

const fn one_u64() -> u64 {
    1
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_one_u64(value: &u64) -> bool {
    *value == 1
}

fn command_attempt_slice_is_empty(value: &&[CommandAttemptRecord]) -> bool {
    value.is_empty()
}

fn command_attempt_id_slice_is_empty(value: &&[CommandAttemptId]) -> bool {
    value.is_empty()
}

fn domain_record_slice_is_empty(value: &&[DomainRecord]) -> bool {
    value.is_empty()
}

fn ingress_record_slice_is_empty(value: &&[IngressRecord]) -> bool {
    value.is_empty()
}

fn maintenance_change_slice_is_empty(value: &&[MaintenanceChangeRecord]) -> bool {
    value.is_empty()
}

const BOUNDARY_STATE_HASH_V1_PREFIX: &str = "v1:";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BoundaryStateHashFormat {
    LegacyV0,
    CommitmentsV1,
}

fn boundary_state_hash_format(value: Option<&str>) -> Result<BoundaryStateHashFormat, CanwuError> {
    match value {
        Some(value) if value.starts_with(BOUNDARY_STATE_HASH_V1_PREFIX) => {
            let hash = &value[BOUNDARY_STATE_HASH_V1_PREFIX.len()..];
            if !is_canonical_hash(hash) {
                return invalid_snapshot("boundary state commitment v1 is not canonical");
            }
            Ok(BoundaryStateHashFormat::CommitmentsV1)
        }
        Some(value) if is_canonical_hash(value) => Ok(BoundaryStateHashFormat::LegacyV0),
        Some(_) => invalid_snapshot("boundary state commitment format is unsupported"),
        None => Ok(BoundaryStateHashFormat::LegacyV0),
    }
}

/// The authoritative runtime.
///
/// It is `Send`: everything it owns is plain data, persistent structures of
/// `Arc` entries, or the `Send + Sync` plugin archive provider, so a host may
/// move a run or a fork to another thread. It is not promised to be `Sync`.
pub struct Simulation {
    state: RuntimeState,
    schema: SchemaRegistry,
    plugins: PluginRegistry,
    /// The host's archive provider and its object cache; host context,
    /// shared by forks, never serialized.
    archive_attachment: Arc<ArchiveAttachment>,
    sync_reaction_depth: usize,
    /// Host diagnostics outside the runtime state; see [`profile`].
    boundary_profiler: profile::BoundaryProfiler,
}

impl Simulation {
    /// Creates a simulation after validating that scenario references are sound.
    pub fn new(seed: u64, scenario: Scenario) -> Result<Self, CanwuError> {
        require_plugin_aware_initial_records(&scenario)?;
        let run_manifest = RunManifest::for_scenario("canwu.inline", "scenario", "1", &scenario)?;
        Self::new_with_configuration_snapshot(
            seed,
            scenario,
            run_manifest,
            RunConfigurationSnapshot::CompatibilityV1,
        )
    }

    /// Creates a simulation and activates the plugins required by initial
    /// application-defined records before returning a snapshot-capable runtime.
    pub fn new_with_plugins(
        seed: u64,
        scenario: Scenario,
        plugins: &[&dyn SimulationPlugin],
    ) -> Result<Self, CanwuError> {
        let run_manifest = RunManifest::for_scenario("canwu.inline", "scenario", "1", &scenario)?;
        Self::new_with_manifest_and_plugins(seed, scenario, run_manifest, plugins)
    }

    /// Creates a simulation with an exact, persisted run environment identity.
    pub fn new_with_manifest(
        seed: u64,
        scenario: Scenario,
        run_manifest: RunManifest,
    ) -> Result<Self, CanwuError> {
        require_plugin_aware_initial_records(&scenario)?;
        Self::new_with_configuration_snapshot(
            seed,
            scenario,
            run_manifest,
            RunConfigurationSnapshot::CompatibilityV1,
        )
    }

    /// Creates a manifested run and activates all initial domain packages before
    /// the runtime can be observed or snapshotted.
    pub fn new_with_manifest_and_plugins(
        seed: u64,
        scenario: Scenario,
        run_manifest: RunManifest,
        plugins: &[&dyn SimulationPlugin],
    ) -> Result<Self, CanwuError> {
        let simulation = Self::new_with_configuration_snapshot(
            seed,
            scenario,
            run_manifest,
            RunConfigurationSnapshot::CompatibilityV1,
        )?;
        Self::activate_initial_plugins(simulation, plugins)
    }

    /// Creates a run whose six policy dimensions are persisted and bound to
    /// the run-configuration artifact in `run_manifest`.
    pub fn new_with_run_configuration(
        seed: u64,
        scenario: Scenario,
        run_manifest: RunManifest,
        mut run_configuration: RunConfiguration,
    ) -> Result<Self, CanwuError> {
        require_plugin_aware_initial_records(&scenario)?;
        run_configuration.canonicalize();
        Self::new_with_configuration_snapshot(
            seed,
            scenario,
            run_manifest,
            RunConfigurationSnapshot::Declared(run_configuration),
        )
    }

    /// Creates a declared-policy run and activates all initial domain packages
    /// before the runtime can be observed or snapshotted.
    pub fn new_with_run_configuration_and_plugins(
        seed: u64,
        scenario: Scenario,
        run_manifest: RunManifest,
        mut run_configuration: RunConfiguration,
        plugins: &[&dyn SimulationPlugin],
    ) -> Result<Self, CanwuError> {
        run_configuration.canonicalize();
        let simulation = Self::new_with_configuration_snapshot(
            seed,
            scenario,
            run_manifest,
            RunConfigurationSnapshot::Declared(run_configuration),
        )?;
        Self::activate_initial_plugins(simulation, plugins)
    }

    fn activate_initial_plugins(
        mut simulation: Self,
        plugins: &[&dyn SimulationPlugin],
    ) -> Result<Self, CanwuError> {
        for plugin in plugins {
            simulation.register_plugin(*plugin)?;
        }
        simulation.ensure_runtime_ready()?;
        Ok(simulation)
    }

    fn new_with_configuration_snapshot(
        seed: u64,
        mut scenario: Scenario,
        mut run_manifest: RunManifest,
        run_configuration: RunConfigurationSnapshot,
    ) -> Result<Self, CanwuError> {
        canonicalize_scenario(&mut scenario);
        validate_scenario(&scenario, &RestoreCancel::never())?;
        manifest::canonicalize(&mut run_manifest);
        manifest::validate(&run_manifest, Some(&scenario), &RestoreCancel::never())?;
        manifest::validate_run_configuration(&run_manifest, &run_configuration)?;
        validate_run_configuration_entities(
            &run_configuration,
            &scenario.entities,
            &scenario.world,
            &scenario.domain_records,
        )?;
        let run_manifest_hash = manifest::hash(&run_manifest)?;
        if scenario
            .world
            .armies
            .iter()
            .any(|army| army.transit.is_some())
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "initial scenarios cannot contain transit without admitted command/event/queue evidence",
            ));
        }
        if scenario
            .world
            .people
            .iter()
            .any(|person| person.transit.is_some())
            || scenario
                .world
                .letters
                .iter()
                .any(|letter| letter.status == LetterStatus::InTransit)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "initial scenarios cannot contain person or letter transit without admitted command/event/queue evidence",
            ));
        }
        let schema = base_schema();
        let plugins = PluginRegistry::default();
        let (_, authority_manifest_hash) =
            authoritative_run_identity(&run_manifest, &run_manifest_hash, &run_configuration)?;
        let authority_root_seed = fresh_authority_root_seed(seed, &authority_manifest_hash)?;
        let core_stream = RandomStreamState::initial(seed, random::core_report_delay_stream());
        let initial_scenario = Some(scenario.clone());
        let initial_domain_record_indexes = InitialRecordIndex::of(initial_scenario.as_ref());
        let current_domain_record_versions = build_current_domain_record_versions(
            initial_scenario.as_ref(),
            scenario.start_time,
            &[],
            &scenario.domain_records,
        )?;
        let mut simulation = Self {
            state: RuntimeState {
                current: RuntimeCurrentState {
                    entities: scenario.entities.into_iter().collect(),
                    people: scenario
                        .world
                        .people
                        .into_iter()
                        .map(|value| (value.id, Arc::new(value)))
                        .collect(),
                    person_availability: PersistentOrdMap::new(),
                    created_persons: PersistentList::new(),
                    letters: scenario
                        .world
                        .letters
                        .into_iter()
                        .map(|value| (value.id, Arc::new(value)))
                        .collect(),
                    governments: scenario
                        .world
                        .governments
                        .into_iter()
                        .map(|value| (value.id, value))
                        .collect(),
                    territories: scenario
                        .world
                        .territories
                        .into_iter()
                        .map(|value| (value.id, value))
                        .collect(),
                    routes: scenario
                        .world
                        .routes
                        .into_iter()
                        .map(|value| (value.id, value))
                        .collect(),
                    armies: scenario
                        .world
                        .armies
                        .into_iter()
                        .map(|value| (value.id, Arc::new(value)))
                        .collect(),
                    knowledge: std::sync::Arc::new(scenario.knowledge),
                    plugin_components: PersistentOrdMap::new(),
                    domain_records: PersistentDomainRecordStore::from_records(
                        scenario
                            .domain_records
                            .into_iter()
                            .map(|record| (record.reference.clone(), record))
                            .collect(),
                    )?,
                    decisions: DecisionState::default(),
                    root_seed: seed,
                    authority_root_seed,
                    random_streams: PersistentOrdMap::unit(core_stream.key.clone(), core_stream),
                },
                scheduler: RuntimeScheduler {
                    initial_time: scenario.start_time,
                    now: scenario.start_time,
                    actions: PersistentOrdMap::new(),
                    pending_ingress: PersistentOrdSet::new(),
                    cancelled_ingress: PersistentOrdSet::new(),
                    transition_manifests: PersistentOrdMap::new(),
                    settled_boundaries: PersistentList::new(),
                    record_changes: record_changes::RecordChangeIndex::default(),
                },
                counters: RuntimeCounters {
                    next_event_id: 1,
                    next_command_id: 1,
                    next_command_attempt_id: 1,
                    next_ingress_id: 1,
                    next_boundary_id: 1,
                    next_random_draw_id: 1,
                    next_knowledge_record_id: 1,
                    next_schedule_sequence: 1,
                    next_correlation_id: 1,
                    next_decision_trace_id: 1,
                    next_person_id: 0,
                    state_revision: 0,
                    admitted_attempt_count: 0,
                    admitted_command_count: 0,
                    admitted_event_count: 0,
                },
                metadata: RuntimeMetadata {
                    initial_scenario: initial_scenario.map(Arc::new),
                    initial_domain_record_indexes,
                    current_domain_record_versions,
                    run_manifest,
                    run_manifest_hash,
                    run_configuration,
                    checkpoint_hash: String::new(),
                    commitment_format_version: COMMITMENT_FORMAT_VERSION,
                    commitment_roots: None,
                    commitment_cache: None,
                    plugin_registration_closed: false,
                    replay_revision_format_version: STATE_REVISION_FORMAT_VERSION,
                    rebound_seat: None,
                },
                evidence: RuntimeEvidence {
                    archived: EvidenceCursor::default(),
                    archived_boundary_head: None,
                    archived_maintenance_root: None,
                    archived_legacy_commands: false,
                    archived_tracked_attempts: false,
                    archived_unqueued_command_history: false,
                    archived_command_requests: PersistentOrdMap::new(),
                    archived_ingress_requests: PersistentOrdMap::new(),
                    archived_decision_requests: PersistentOrdMap::new(),
                    archived_decision_command_requests: PersistentOrdSet::new(),
                    retired_command_requests: state::RetiredRequestIds::default(),
                    events: state::SharedJournal::default(),
                    commands: state::RetainedJournal::default(),
                    command_attempts: state::RetainedJournal::default(),
                    ingress: state::RetainedJournal::default(),
                    command_index: state::CommandHistoryIndex::default(),
                    boundaries: state::SharedJournal::default(),
                    random_draws: state::SharedJournal::default(),
                    archived_segment_headers: PersistentList::new(),
                    archived_evidence_receipts: PersistentOrdMap::new(),
                    keyed_draws: random::KeyedDrawLedger::default(),
                    sealed_times: EvidenceTimeIndex::default(),
                    pinned: continuation::PinnedEvidence::default(),
                    continuation_base: None,
                },
            },
            schema,
            plugins,
            archive_attachment: Arc::new(ArchiveAttachment::detached()),
            sync_reaction_depth: 0,
            boundary_profiler: profile::BoundaryProfiler::default(),
        };
        simulation.refresh_checkpoint_hash()?;
        Ok(simulation)
    }

    pub fn demo(seed: u64) -> Result<(Self, DemoIds), CanwuError> {
        let (scenario, ids) = demo_scenario();
        Self::new(seed, scenario).map(|simulation| (simulation, ids))
    }

    pub fn register_plugin<P: SimulationPlugin + ?Sized>(
        &mut self,
        plugin: &P,
    ) -> Result<(), CanwuError> {
        self.register_plugin_watched(plugin, true, &RestoreCancel::never())
    }

    /// [`Self::register_plugin`], checking `cancel`. A continuation restore
    /// passes `false` for `refresh_hash`: it computes the checkpoint hash once,
    /// after the last plugin, and compares it with the checkpoint's then.
    fn register_plugin_watched<P: SimulationPlugin + ?Sized>(
        &mut self,
        plugin: &P,
        refresh_hash: bool,
        cancel: &RestoreCancel<'_>,
    ) -> Result<(), CanwuError> {
        let plugin_name = plugin.name().trim();
        if plugin_name.is_empty() || plugin_name != plugin.name() {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "plugin name must be non-empty and have no surrounding whitespace",
            ));
        }
        let rehydrating = self.plugins.descriptors.contains_key(plugin_name)
            && !self.plugins.active_plugins.contains(plugin_name);
        if self.state.metadata.plugin_registration_closed && !rehydrating {
            return Err(CanwuError::new(
                ErrorCode::PluginRegistrationClosed,
                "new plugins must be registered before authoritative execution begins",
            ));
        }
        let state_start = self.state.clone();
        let schema_start = self.schema.clone();
        let plugins_start = self.plugins.clone();
        let result = (|| {
            self.plugins.register(plugin, &mut self.schema)?;
            self.invalidate_commitments(
                CommitmentDomains::RANDOM_STREAMS | CommitmentDomains::IDENTITY,
            );
            if !self.plugins.record_schemas.is_empty()
                && self.state.metadata.initial_scenario.is_none()
            {
                return Err(CanwuError::new(
                    ErrorCode::UnsupportedSnapshotVersion,
                    "this snapshot predates manifest-bound domain-record genesis and cannot activate record schemas",
                ));
            }
            records::validate_records_for_owner(
                &self.state.current.domain_records,
                &self.plugins.record_schemas,
                plugin_name,
                self.state.scheduler.now,
                &|entity| runtime_entity_exists(&self.state, entity),
                cancel,
            )?;
            restore_stages::ended_for("plugin: register it and check its records", plugin_name);
            // The plugin's schemas are known from here: refuse its
            // initial-scenario records that no seal could accept.
            persistence::validate_initial_evidence_declarations(
                self.bound_initial_scenario()
                    .into_iter()
                    .flat_map(|scenario| &scenario.domain_records)
                    .filter(|record| record.owner == plugin_name),
                &self.plugins.record_schemas,
            )?;
            let mut pace = cancel.pace();
            let activation_records = self
                .state
                .current
                .domain_records
                .values()
                .filter(|record| record.owner == plugin_name)
                .map(|record| {
                    pace.tick()?;
                    Ok(record.clone())
                })
                .collect::<Result<Vec<_>, CanwuError>>()?;
            restore_stages::ended_for("plugin: copy its records", plugin_name);
            let committed_boundary_count = self.evidence_cursor()?.boundary_count;
            plugin.validate_activation_in(
                &activation_records,
                &plugins::PluginActivationContext::new(
                    plugin_name,
                    committed_boundary_count,
                    &self.state.evidence,
                    &self.plugins.random_stream_owners,
                )
                .watching(cancel),
            )?;
            restore_stages::ended_for("plugin: its own activation check", plugin_name);
            // Before the copy of its records is freed, which takes a while.
            cancel.check()?;
            for stream in self.plugins.random_stream_owners.keys() {
                self.state
                    .current
                    .random_streams
                    .entry(stream.clone())
                    .or_insert_with(|| {
                        RandomStreamState::initial(self.state.current.root_seed, stream.clone())
                    });
            }
            if refresh_hash {
                self.refresh_checkpoint_hash_watched(cancel)?;
            }
            Ok(())
        })();
        restore_stages::ended_for("plugin: free the copy of its records", plugin_name);
        if let Err(error) = result {
            self.state = state_start;
            self.schema = schema_start;
            self.plugins = plugins_start;
            return Err(error);
        }
        Ok(())
    }

    fn ensure_runtime_ready(&self) -> Result<(), CanwuError> {
        // Initial construction, snapshot restore, and plugin activation perform
        // the complete domain-record audit. Thereafter all public mutations go
        // through affected-closure validation on the persistent store. Repeating
        // the cold audit here would deserialize every untouched plugin payload
        // before every ingress and boundary, defeating Format-8 shard isolation.
        self.plugins.ensure_active()
    }

    fn bound_initial_scenario(&self) -> Option<&Scenario> {
        self.state.metadata.initial_scenario.as_deref()
    }

    #[must_use]
    pub const fn time(&self) -> SimTime {
        self.state.scheduler.now
    }

    #[must_use]
    pub const fn run_manifest(&self) -> &RunManifest {
        &self.state.metadata.run_manifest
    }

    #[must_use]
    pub const fn run_configuration(&self) -> &RunConfigurationSnapshot {
        &self.state.metadata.run_configuration
    }

    #[must_use]
    /// Returns the persisted authoritative transaction revision.
    ///
    /// Accepted commands, persisted expected rejections, and completed
    /// settlement boundaries each advance it exactly once. Failed work, exact
    /// retries, bare clock movement, queued but unadmitted ingress, and plugin
    /// setup do not advance it; use the expected-time guard with external
    /// commands to detect clock and scheduled-work advancement.
    pub const fn revision(&self) -> u64 {
        self.state.counters.state_revision
    }

    #[must_use]
    pub fn run_manifest_hash(&self) -> &str {
        &self.state.metadata.run_manifest_hash
    }

    #[must_use]
    pub fn checkpoint_hash(&self) -> &str {
        &self.state.metadata.checkpoint_hash
    }

    /// Hash of simulated state and causal evidence. Run-purpose, controller,
    /// seat, observation, interaction, and trace policy remain save identity
    /// but are deliberately excluded from this authoritative result identity.
    ///
    /// It is the commitment-format state hash (`v1:` over the canonical
    /// commitment roots), whose journal roots cover the whole history, so a
    /// run that sealed evidence, a run that did not, and a restored run with
    /// the same state report the same hash. Before 0.16.0 it hashed the
    /// retained journals, so a sealed run reported another value.
    pub fn authoritative_state_hash(&self) -> Result<String, CanwuError> {
        match &self.state.metadata.commitment_roots {
            Some(roots)
                if self.state.metadata.commitment_format_version == COMMITMENT_FORMAT_VERSION =>
            {
                boundary_state_hash_for_commitments(roots)
            }
            _ => self.compute_boundary_state_hash(),
        }
    }

    pub fn entities(&self) -> impl Iterator<Item = &EntityRef> {
        self.state.current.entities.iter()
    }

    #[must_use]
    pub fn entity_exists(&self, entity: &EntityRef) -> bool {
        runtime_entity_exists(&self.state, entity)
    }

    #[must_use]
    pub fn world(&self) -> WorldSnapshot {
        WorldSnapshot {
            people: self
                .state
                .current
                .people
                .values()
                .map(|value| Person::clone(value))
                .collect(),
            governments: self.state.current.governments.values().cloned().collect(),
            territories: self.state.current.territories.values().cloned().collect(),
            routes: self.state.current.routes.values().cloned().collect(),
            armies: self
                .state
                .current
                .armies
                .values()
                .map(|value| Army::clone(value))
                .collect(),
            letters: self
                .state
                .current
                .letters
                .values()
                .map(|value| LetterCargo::clone(value))
                .collect(),
        }
    }

    #[must_use]
    pub fn knowledge(&self) -> &KnowledgeSnapshot {
        &self.state.current.knowledge
    }

    /// The global IDs of a holder's current records of one schema kind that
    /// carry every one of `subjects`, from the committed ledger: what
    /// [`SimulationView::knowledge_heads`] returns in a boundary system for
    /// the same committed state before anything is staged in its boundary.
    ///
    /// The same bound and order apply: at most
    /// [`KnowledgeLimitsV1::relations_per_record`] IDs, ascending, the newest
    /// when more match ([`KnowledgeHeads::truncated`]). The read walks the
    /// holder's index of current records, never its whole ledger, and
    /// computes no read cut or projection hash.
    ///
    /// A trusted-host read: it answers for any holder. Show a holder's
    /// records only to that holder's actor; player-facing reads go through
    /// a restricted viewer.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::KnowledgeLimitExceeded`] when `subjects` lists more than
    /// [`KnowledgeLimitsV1::relations_per_record`] subjects, as the view
    /// refuses.
    pub fn knowledge_heads(
        &self,
        holder: &canwu_core::KnowledgeHolderRef,
        kind: &canwu_core::KnowledgeRecordKind,
        subjects: &[KnowledgeSubject],
    ) -> Result<KnowledgeHeads, CanwuError> {
        let limit = KnowledgeLimitsV1::CURRENT.relations_per_record;
        if subjects.len() > limit {
            return Err(CanwuError::new(
                ErrorCode::KnowledgeLimitExceeded,
                "knowledge head subject filter exceeds the record relation limit",
            ));
        }
        Ok(knowledge::current_heads_at_cut(
            holder,
            kind,
            subjects,
            &self.state.current.knowledge.records,
            None,
            limit,
        ))
    }

    /// A holder's current records of one schema kind that carry every one of
    /// `subjects`, newest first in publication order (descending global
    /// record ID, not `learned_at`), each as the holder-relative view a
    /// knowledge page returns ([`HolderLedger::current_record_views`]).
    ///
    /// They are the records a `CurrentHeads` page of
    /// [`SimulationView::knowledge_records`] returns at the same committed
    /// state when it names every schema version of the kind and those
    /// subjects; sorting them by `(learned_at, id)` gives the page's order. The iterator reads the
    /// holder's index of current records lazily and computes no read cut or
    /// projection hash, so a caller pays for the records it takes; a caller
    /// that needs a cursor bound to a read cut pages with the admin query.
    ///
    /// A trusted-host read: it returns any holder's payloads. The host
    /// selects the records of the holder whose actor it shows before
    /// anything reaches an actor.
    pub fn knowledge_current_records<'a>(
        &'a self,
        holder: &'a canwu_core::KnowledgeHolderRef,
        kind: &'a canwu_core::KnowledgeRecordKind,
        subjects: &'a [KnowledgeSubject],
    ) -> impl Iterator<Item = KnowledgeRecordView> + 'a {
        self.state
            .current
            .knowledge
            .records
            .get(holder)
            .into_iter()
            .flat_map(move |ledger| ledger.current_record_views(kind, subjects))
    }

    /// The retention a registered knowledge schema declares, or `None` for a
    /// schema this run does not register.
    #[must_use]
    pub fn knowledge_retention(&self, schema: &KnowledgeSchemaId) -> Option<KnowledgeRetention> {
        self.plugins
            .knowledge_schemas
            .get(schema)
            .map(|(_, schema)| schema.retention)
    }

    #[must_use]
    pub fn events(&self) -> &[SimEvent] {
        &self.state.evidence.events
    }

    #[must_use]
    pub fn command_log(&self) -> &[CommandRecord] {
        &self.state.evidence.commands
    }

    #[must_use]
    pub fn command_attempts(&self) -> &[CommandAttemptRecord] {
        &self.state.evidence.command_attempts
    }

    #[must_use]
    pub fn ingress_log(&self) -> &[IngressRecord] {
        &self.state.evidence.ingress
    }

    /// Every ingress record still queued, in queue order: the order in which
    /// boundaries admit them (due time, class, priority from the highest,
    /// issue time, and ID). It lists the records the retained journal holds
    /// and those a seal or a continuation restore keeps as pinned evidence, so
    /// a sealed or restored run answers as its unsealed twin does, whereas
    /// [`Self::ingress_log`] holds only the retained tail. A record leaves the
    /// list when a boundary admits it or a cancellation withdraws it.
    ///
    /// This is a trusted-host read of the whole queue, unfiltered: host
    /// commands and packets, decision ingress, other plugins' internal
    /// packets, boundary-generated work, and calendar and maintenance
    /// requests, with their payloads. Never show it to an actor as it is.
    /// Select the items the host issued (for example those with no `cause`,
    /// which the boundary ledger counts as host ingress) and project them. It
    /// reads current state only and changes no persisted state, hash, or
    /// journal. The queue has no engine cap, so this is an iterator.
    pub fn pending_ingress(&self) -> impl Iterator<Item = &IngressRecord> + '_ {
        let evidence = &self.state.evidence;
        // Every queued key resolves: the retained journal holds its record,
        // or a seal or a continuation restore pinned it (a continuation
        // checkpoint that does not pin a pending record is refused).
        self.state
            .scheduler
            .pending_ingress
            .iter()
            .filter_map(move |key| {
                let record = evidence.ingress_record(key.id);
                debug_assert!(record.is_some(), "queued ingress {} has no record", key.id);
                record
            })
    }

    #[must_use]
    pub fn domain_record(&self, reference: &DomainRecordRef) -> Option<&DomainRecord> {
        self.state.current.domain_records.get(reference)
    }

    /// The current version of one domain record as the run's own shared
    /// copy, which a host may keep after the run moves on without copying
    /// the record.
    ///
    /// It is the very allocation [`Simulation::domain_record`] reads. Every
    /// write of a record stores a new allocation, and the run and its forks
    /// share the allocation of a record no write has touched since. While a
    /// host keeps a copy, [`Arc::ptr_eq`] with the copy the run holds now is
    /// therefore true exactly when the record is the one the host kept
    /// (another run, or a fork that wrote it, holds another allocation), so a
    /// host can tell an unchanged record from a changed one without comparing
    /// payloads or trusting version numbers.
    #[must_use]
    pub fn domain_record_shared(&self, reference: &DomainRecordRef) -> Option<Arc<DomainRecord>> {
        records::DomainRecordRead::get_shared(&self.state.current.domain_records, reference)
    }

    /// The current domain records of one kind, in reference order, read
    /// from the store's ordered keys: the records of the kind and a search
    /// for the first, not every record of the run.
    pub fn domain_records_of_kind(
        &self,
        kind: &DomainRecordKind,
    ) -> impl Iterator<Item = &DomainRecord> + '_ {
        let kind = kind.clone();
        records::DomainRecordRead::range_from(
            &self.state.current.domain_records,
            DomainRecordRef {
                kind: kind.clone(),
                id: String::new(),
            },
            false,
        )
        .take_while(move |(reference, _)| reference.kind == kind)
        .map(|(_, record)| record)
    }

    /// Returns whether an exact domain-record version exists in current or retained evidence.
    #[must_use]
    pub fn domain_record_version_evidence_exists(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> bool {
        !matches!(
            validation::resolve_evidence_reference(
                &validation::RuntimeValidationContext::new(&self.state),
                &EvidenceRef::DomainRecordVersion(reference.clone()),
            ),
            validation::EvidenceAvailability::Missing
        )
    }

    /// Returns whether a generic evidence identity is retained or archived.
    #[must_use]
    pub fn evidence_exists(&self, reference: &EvidenceRef) -> bool {
        !matches!(
            validation::resolve_evidence_reference(
                &validation::RuntimeValidationContext::new(&self.state),
                reference,
            ),
            validation::EvidenceAvailability::Missing
        )
    }

    /// Returns when evidence first became authoritative.
    ///
    /// A sealed event, command, attempt, ingress record, boundary, or draw
    /// answers as in an unsealed run. `None` means the evidence does not
    /// exist at this cut, or is a sealed domain-record version that is not
    /// current and that the continuation closure does not keep. Proposed
    /// same-boundary evidence is available through
    /// [`SimulationView::evidence_time`] while its boundary is being built.
    #[must_use]
    pub fn evidence_time(&self, reference: &EvidenceRef) -> Option<SimTime> {
        retained_evidence_time(&self.state, reference)
    }

    /// Resolves the retained record body for one exact domain-record version.
    ///
    /// Returns `None` when the version does not exist and also when a seal
    /// removed its body; this host read does not tell the two apart, so a
    /// host check that uses it depends on what the run has sealed. The current
    /// version resolves to its live body even after its establishing boundary
    /// is sealed. Boundary systems read
    /// [`SimulationView::domain_record_version`], which reports a removed
    /// body as `EvidenceContentUnavailable`.
    #[must_use]
    pub fn domain_record_version(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> Option<DomainRecord> {
        retained_domain_record_version(&self.state, reference)
    }

    /// Resolves an exact domain-record version whose body and establishment
    /// time do not depend on how much evidence a seal kept: the committed
    /// current version of its record, or an initial-scenario version.
    ///
    /// Any other version returns `None`, even while its evidence is retained,
    /// because a seal can remove its body and time while exact replay keeps
    /// them. A host check that must give the same answer on a sealed run, an
    /// unsealed fork, a restore, and an exact replay reads versions through
    /// this; it is the host form of
    /// [`SimulationView::replay_stable_domain_record_version`].
    #[must_use]
    pub fn replay_stable_domain_record_version(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> Option<(DomainRecord, SimTime)> {
        if !matches!(
            reference.established_by,
            DomainRecordVersionSource::InitialScenario
        ) && live_current_domain_record_version(&self.state, reference).is_none()
        {
            return None;
        }
        retained_domain_record_version(&self.state, reference).zip(retained_evidence_time(
            &self.state,
            &EvidenceRef::DomainRecordVersion(reference.clone()),
        ))
    }

    /// Returns the exact evidence identity for the authoritative current
    /// version without manufacturing an initial-scenario source after
    /// compaction.
    pub fn current_domain_record_version(
        &self,
        reference: &DomainRecordRef,
    ) -> Result<Option<DomainRecordVersionRef>, CanwuError> {
        current_domain_record_version(&self.state, reference)
    }

    #[must_use]
    pub fn typed_domain_record<T: DomainRecordType>(
        &self,
        reference: &TypedDomainRecordRef<T>,
    ) -> Option<&DomainRecord> {
        self.domain_record(reference.as_untyped())
    }

    pub fn domain_records(&self) -> impl Iterator<Item = &DomainRecord> {
        self.state.current.domain_records.values()
    }

    /// Returns one revision-bound page of authoritative domain records.
    ///
    /// Pass the revision returned by the first page on every subsequent page.
    /// A mutation between pages is rejected instead of mixing two read cuts.
    pub fn domain_record_page(
        &self,
        kind: &DomainRecordKind,
        after: Option<&DomainRecordRef>,
        limit: usize,
        expected_revision: Option<u64>,
    ) -> Result<DomainRecordPage, CanwuError> {
        validate_domain_record_page_request(kind, after, limit)?;
        let revision = self.revision();
        if expected_revision.is_some_and(|expected| expected != revision) {
            return Err(CanwuError::new(
                ErrorCode::SimulationRevisionConflict,
                format!(
                    "domain-record page expected revision {expected_revision:?}, current revision is {revision}"
                ),
            ));
        }
        let requested = limit.checked_add(1).unwrap_or(limit);
        let mut records =
            domain_record_candidates(&self.state.current.domain_records, kind, after, requested)
                .into_values()
                .collect::<Vec<_>>();
        let has_more = records.len() > limit;
        records.truncate(limit);
        let next = has_more
            .then(|| records.last().map(|record| record.reference.clone()))
            .flatten();
        Ok(DomainRecordPage {
            kind: kind.clone(),
            revision,
            records,
            next,
        })
    }

    #[must_use]
    pub fn boundaries(&self) -> &[BoundaryRecord] {
        &self.state.evidence.boundaries
    }

    /// The ID of the latest committed boundary, from the boundary counter, so
    /// it does not depend on whether that boundary's record is still retained.
    #[must_use]
    pub fn latest_boundary_id(&self) -> Option<BoundaryId> {
        self.state
            .counters
            .next_boundary_id
            .checked_sub(1)
            .filter(|id| *id != 0)
            .map(BoundaryId::new)
    }

    #[must_use]
    pub fn random_draws(&self) -> &[RandomDrawRecord] {
        &self.state.evidence.random_draws
    }

    #[must_use]
    pub fn boundary_head_hash(&self) -> Option<&str> {
        self.state.evidence.boundary_head_hash()
    }

    #[must_use]
    pub const fn schema(&self) -> &SchemaRegistry {
        &self.schema
    }

    pub fn plugin_descriptors(&self) -> impl Iterator<Item = &PluginDescriptor> {
        self.plugins.descriptors()
    }

    /// Returns the persisted audience declaration for a plugin event.
    ///
    /// Built-in event visibility remains part of the public actor-relative
    /// projection. Unlisted plugin event types deliberately resolve to
    /// [`EventAudience::Private`].
    #[must_use]
    pub fn event_audience(&self, event: &SimEvent) -> EventAudience {
        match event.kind.event_type() {
            PLUGIN => event
                .kind
                .plugin_identity()
                .map_or(EventAudience::Private, |(plugin, event_type)| {
                    self.plugins.event_audience(plugin, event_type)
                }),
            KNOWLEDGE_PUBLISHED => KnowledgePublished::decode(&event.kind)
                .map_or(EventAudience::Private, |payload| {
                    EventAudience::KnowledgeHolders(payload.holders)
                }),
            _ => EventAudience::Private,
        }
    }

    ///
    /// # Panics
    ///
    /// Panics only if a runtime object was constructed without its required
    /// Format 9 initial scenario, which is prevented by the public loaders.
    #[must_use]
    pub fn replay_journal(&self) -> ReplayJournal {
        ReplayJournal {
            engine_version: ENGINE_VERSION.to_owned(),
            snapshot_format_version: SNAPSHOT_FORMAT_VERSION,
            root_seed: self.state.current.root_seed,
            initial_scenario: self
                .bound_initial_scenario()
                .cloned()
                .expect("Format 9 runs always retain their initial scenario"),
            authority_root_seed: self.state.current.authority_root_seed,
            run_manifest: self.state.metadata.run_manifest.clone(),
            run_manifest_hash: self.state.metadata.run_manifest_hash.clone(),
            run_configuration: self.state.metadata.run_configuration.clone(),
            plugin_descriptors: self.plugins.descriptors().cloned().collect(),
            plugin_registration_closed: self.state.metadata.plugin_registration_closed,
            commands: self.state.evidence.commands.to_vec(),
            command_attempts: self.state.evidence.command_attempts.to_vec(),
            ingress: self.state.evidence.ingress.to_vec(),
            boundaries: self.state.evidence.boundaries.to_vec(),
            final_time: self.state.scheduler.now,
            checkpoint_hash: self.state.metadata.checkpoint_hash.clone(),
            commitment_format_version: self.state.metadata.commitment_format_version,
            revision_format_version: self.state.metadata.replay_revision_format_version,
            final_revision: self.state.counters.state_revision,
        }
    }

    /// Returns the durable external-delivery outbox derived from committed
    /// boundary emissions. Entries are deterministic and never re-sent by
    /// exact replay; the host owns delivery retries and acknowledgement.
    pub fn outbox_entries(&self) -> Result<Vec<OutboxEntry>, CanwuError> {
        Self::outbox_entries_for_boundaries(
            &self.state.metadata.run_manifest_hash,
            &self.state.evidence.boundaries,
        )
    }

    pub(crate) fn outbox_entries_for_boundaries(
        run_manifest_hash: &str,
        boundaries: &[BoundaryRecord],
    ) -> Result<Vec<OutboxEntry>, CanwuError> {
        let mut entries = Vec::new();
        for boundary in boundaries {
            for (index, emission) in boundary.emissions.iter().enumerate() {
                let emission_index = u64::try_from(index).map_err(|_| {
                    CanwuError::new(
                        ErrorCode::IdentifierExhausted,
                        "outbox emission index exceeds the persistent identifier space",
                    )
                })?;
                let delivery_id = canonical_hash(
                    "canwu.outbox.delivery.v1",
                    &(
                        run_manifest_hash,
                        boundary.id,
                        emission.event,
                        emission_index,
                    ),
                )?;
                entries.push(OutboxEntry {
                    delivery_id,
                    boundary: boundary.id,
                    event: emission.event,
                    emission_index,
                    plugin: emission.plugin.clone(),
                    system: emission.system.clone(),
                });
            }
        }
        Ok(entries)
    }

    fn compute_boundary_state_hash_for(
        &mut self,
        format: BoundaryStateHashFormat,
    ) -> Result<String, CanwuError> {
        match format {
            BoundaryStateHashFormat::LegacyV0 => self.compute_boundary_state_hash(),
            BoundaryStateHashFormat::CommitmentsV1 => {
                let roots = self.refresh_runtime_commitment_roots(&RestoreCancel::never())?;
                boundary_state_hash_for_commitments(&roots)
            }
        }
    }

    fn compute_boundary_state_hash(&self) -> Result<String, CanwuError> {
        let world = self.world();
        let entities: Vec<_> = self.state.current.entities.iter().cloned().collect();
        let plugin_components: Vec<_> = self
            .state
            .current
            .plugin_components
            .values()
            .map(AsRef::as_ref)
            .collect();
        let domain_records: Vec<_> = self
            .state
            .current
            .domain_records
            .values()
            .cloned()
            .collect();
        let plugin_descriptors: Vec<_> = self.plugins.descriptors().cloned().collect();
        let scheduled: Vec<_> = self
            .state
            .scheduler
            .actions
            .iter()
            .map(|(key, action)| ScheduledRecord {
                key: key.clone(),
                action: ScheduledAction::clone(action),
            })
            .collect();
        let random_streams: Vec<_> = self
            .state
            .current
            .random_streams
            .values()
            .cloned()
            .collect();
        let (authoritative_manifest, authoritative_manifest_hash) = authoritative_run_identity(
            &self.state.metadata.run_manifest,
            &self.state.metadata.run_manifest_hash,
            &self.state.metadata.run_configuration,
        )?;
        let transition_manifests: Vec<_> =
            self.state.scheduler.transition_manifests.values().collect();
        state_hash(&StateHashMaterial {
            engine_version: ENGINE_VERSION,
            snapshot_format_version: SNAPSHOT_FORMAT_VERSION,
            run_manifest: &authoritative_manifest,
            run_manifest_hash: &authoritative_manifest_hash,
            initial_time: self.state.scheduler.initial_time,
            initial_scenario: self.bound_initial_scenario().map(CommittedScenario::of),
            now: self.state.scheduler.now,
            plugin_registration_closed: self.state.metadata.plugin_registration_closed,
            entities: hashing::committed_entities(&entities, &world),
            world: &world,
            person_availability: hashing::AvailabilityTable::Runtime(
                &self.state.current.person_availability,
            ),
            created_persons: hashing::CreatedPersonList::Runtime(
                &self.state.current.created_persons,
            ),
            knowledge: &self.state.current.knowledge,
            events: &self.state.evidence.events,
            commands: &self.state.evidence.commands,
            command_attempts: &self.state.evidence.command_attempts,
            ingress: &self.state.evidence.ingress,
            plugin_components: &plugin_components,
            domain_records: &domain_records,
            decisions: &self.state.current.decisions,
            plugin_descriptors: &plugin_descriptors,
            schema: &self.schema,
            scheduled: &scheduled,
            transition_manifests: &transition_manifests,
            root_seed: self.state.current.root_seed,
            authority_root_seed: self.state.current.authority_root_seed,
            random_streams: &random_streams,
            random_draws: &self.state.evidence.random_draws,
            next_event_id: self.state.counters.next_event_id,
            next_command_id: self.state.counters.next_command_id,
            next_command_attempt_id: self.state.counters.next_command_attempt_id,
            next_ingress_id: self.state.counters.next_ingress_id,
            next_boundary_id: self.state.counters.next_boundary_id,
            next_random_draw_id: self.state.counters.next_random_draw_id,
            next_knowledge_record_id: self.state.counters.next_knowledge_record_id,
            next_schedule_sequence: self.state.counters.next_schedule_sequence,
            next_correlation_id: self.state.counters.next_correlation_id,
            next_decision_trace_id: self.state.counters.next_decision_trace_id,
            next_person_id: self.state.counters.next_person_id,
        })
    }

    fn compute_commitment_root_updates(
        &self,
        needs: CommitmentDomains,
        cancel: &RestoreCancel<'_>,
    ) -> Result<RuntimeCommitmentRootUpdates, CanwuError> {
        let world = needs
            .contains(CommitmentDomains::WORLD)
            .then(|| {
                let world = self.world();
                let entities: Vec<_> = self.state.current.entities.iter().cloned().collect();
                world_commitment_root(
                    &world,
                    &entities,
                    hashing::AvailabilityTable::Runtime(&self.state.current.person_availability),
                    hashing::CreatedPersonList::Runtime(&self.state.current.created_persons),
                )
            })
            .transpose()?;
        let knowledge = needs
            .contains(CommitmentDomains::KNOWLEDGE)
            .then(|| self.knowledge_commitment_update())
            .transpose()?;
        restore_stages::ended("commitments: world and knowledge");
        cancel.check()?;
        let plugin_components = needs
            .contains(CommitmentDomains::PLUGIN_COMPONENTS)
            .then(|| {
                let values: Vec<_> = self
                    .state
                    .current
                    .plugin_components
                    .values()
                    .map(AsRef::as_ref)
                    .collect();
                plugin_component_commitment_root(&values)
            })
            .transpose()?;
        let domain_records = needs
            .contains(CommitmentDomains::DOMAIN_RECORDS)
            .then(|| {
                self.state
                    .current
                    .domain_records
                    .commitment_root_watched(cancel)
            })
            .transpose()?;
        restore_stages::ended("commitments: components and records");
        cancel.check()?;
        let decisions = needs
            .contains(CommitmentDomains::DECISIONS)
            .then(|| decision_commitment_root(&self.state.current.decisions))
            .transpose()?;
        let scheduler = needs
            .contains(CommitmentDomains::SCHEDULER)
            .then(|| {
                let scheduled: Vec<_> = self
                    .state
                    .scheduler
                    .actions
                    .iter()
                    .map(|(key, action)| ScheduledRecord {
                        key: key.clone(),
                        action: ScheduledAction::clone(action),
                    })
                    .collect();
                let transition_manifests: Vec<_> =
                    self.state.scheduler.transition_manifests.values().collect();
                scheduler_commitment_root(
                    self.state.scheduler.now,
                    &scheduled,
                    &transition_manifests,
                )
            })
            .transpose()?;
        let random_streams = needs
            .contains(CommitmentDomains::RANDOM_STREAMS)
            .then(|| {
                let values: Vec<_> = self
                    .state
                    .current
                    .random_streams
                    .values()
                    .cloned()
                    .collect();
                random_stream_commitment_root(&values)
            })
            .transpose()?;
        let identity = if needs.contains(CommitmentDomains::IDENTITY) {
            let descriptors: Vec<_> = self.plugins.descriptors().cloned().collect();
            let (manifest, manifest_hash) = authoritative_run_identity(
                &self.state.metadata.run_manifest,
                &self.state.metadata.run_manifest_hash,
                &self.state.metadata.run_configuration,
            )?;
            let initial_scenario = self.bound_initial_scenario().map(CommittedScenario::of);
            Some(identity_commitment_root(
                ENGINE_VERSION,
                SNAPSHOT_FORMAT_VERSION,
                &manifest,
                &manifest_hash,
                self.state.scheduler.initial_time,
                initial_scenario.as_ref(),
                self.state.current.authority_root_seed,
                &descriptors,
                &self.schema,
                cancel,
            )?)
        } else {
            None
        };
        let (knowledge, knowledge_actors) = match knowledge {
            Some((root, actors)) => (Some(root), Some(actors)),
            None => (None, None),
        };
        Ok(RuntimeCommitmentRootUpdates {
            world,
            knowledge,
            knowledge_actors,
            plugin_components,
            domain_records,
            decisions,
            scheduler,
            random_streams,
            identity,
        })
    }

    /// Recombines the knowledge root from the cached actor sub-root and the
    /// ledgers' chunked root. The actor sub-root is hashed again only when
    /// the actor projection changed; the ledgers keep their chunk and holder
    /// roots, refreshed when a boundary commits, so the root costs a pass
    /// over the holder roots, not a hash of what is held.
    fn knowledge_commitment_update(&self) -> Result<(String, String), CanwuError> {
        let cache = self.state.metadata.commitment_cache.as_ref();
        let knowledge = &self.state.current.knowledge;
        let actors = match cache.and_then(|cache| cache.knowledge_actors.clone()) {
            Some(actors) => actors,
            None => knowledge_actor_commitment_root(&knowledge.actors)?,
        };
        let root = knowledge_commitment_root_from_parts(&actors, &knowledge.records)?;
        Ok((root, actors))
    }

    fn invalidate_commitments(&mut self, domains: CommitmentDomains) {
        if let Some(cache) = self.state.metadata.commitment_cache.as_mut() {
            cache.invalidate(domains);
        }
    }

    fn refresh_runtime_commitment_roots(
        &mut self,
        cancel: &RestoreCancel<'_>,
    ) -> Result<CommitmentRoots, CanwuError> {
        if self.state.metadata.commitment_format_version != COMMITMENT_FORMAT_VERSION {
            return Err(CanwuError::new(
                ErrorCode::UnsupportedSnapshotVersion,
                format!(
                    "commitment format {} cannot produce boundary state commitment v1",
                    self.state.metadata.commitment_format_version
                ),
            ));
        }
        let needs = {
            if self.state.metadata.commitment_cache.is_none() {
                self.state.metadata.commitment_cache = Some(Box::new(
                    RuntimeCommitmentCache::from_evidence(&self.state.evidence)?,
                ));
            }
            let cache = self
                .state
                .metadata
                .commitment_cache
                .as_mut()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidSnapshot,
                        "commitment cache is unavailable while refreshing runtime roots",
                    )
                })?;
            cache.sync(&self.state.evidence)?;
            cache.needs()
        };
        let updates = self.compute_commitment_root_updates(needs, cancel)?;
        let boundary_head = self.boundary_head_hash().map(str::to_owned);
        let control = ControlCommitmentMaterial {
            plugin_registration_closed: self.state.metadata.plugin_registration_closed,
            next_event_id: self.state.counters.next_event_id,
            next_command_id: self.state.counters.next_command_id,
            next_command_attempt_id: self.state.counters.next_command_attempt_id,
            next_ingress_id: self.state.counters.next_ingress_id,
            next_boundary_id: self.state.counters.next_boundary_id,
            next_random_draw_id: self.state.counters.next_random_draw_id,
            next_knowledge_record_id: self.state.counters.next_knowledge_record_id,
            next_schedule_sequence: self.state.counters.next_schedule_sequence,
            next_correlation_id: self.state.counters.next_correlation_id,
            next_decision_trace_id: self.state.counters.next_decision_trace_id,
            next_person_id: self.state.counters.next_person_id,
        };
        let (domain_roots, journal_roots) = {
            let cache = self
                .state
                .metadata
                .commitment_cache
                .as_mut()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidSnapshot,
                        "commitment cache is unavailable while applying root updates",
                    )
                })?;
            cache.apply(updates);
            (cache.domain_roots()?, cache.roots()?)
        };
        runtime_commitment_roots(
            &domain_roots,
            &journal_roots,
            self.state.current.root_seed,
            boundary_head.as_deref(),
            &control,
        )
    }

    fn refresh_checkpoint_hash(&mut self) -> Result<(), CanwuError> {
        self.refresh_checkpoint_hash_watched(&RestoreCancel::never())
    }

    fn refresh_checkpoint_hash_watched(
        &mut self,
        cancel: &RestoreCancel<'_>,
    ) -> Result<(), CanwuError> {
        if self.state.metadata.commitment_format_version == COMMITMENT_FORMAT_VERSION {
            let roots = self.refresh_runtime_commitment_roots(cancel)?;
            self.state.metadata.checkpoint_hash = checkpoint_hash_for_commitments(
                &roots,
                &self.state.metadata.run_manifest_hash,
                self.state.metadata.commitment_format_version,
                STATE_REVISION_FORMAT_VERSION,
                self.state.counters.state_revision,
                self.state.metadata.replay_revision_format_version,
                self.state.metadata.rebound_seat.as_deref(),
            )?;
            self.state.metadata.commitment_roots = Some(roots);
            restore_stages::ended("commitments: the rest and the checkpoint hash");
        } else if self.state.metadata.commitment_format_version == 0 {
            let state_hash = self.compute_boundary_state_hash()?;
            self.state.metadata.checkpoint_hash = checkpoint_hash_for_configuration(
                &state_hash,
                self.boundary_head_hash(),
                &self.state.metadata.run_manifest_hash,
                &self.state.metadata.run_configuration,
                STATE_REVISION_FORMAT_VERSION,
                self.state.counters.state_revision,
                self.state.metadata.replay_revision_format_version,
            )?;
            self.state.metadata.commitment_roots = None;
            self.state.metadata.commitment_cache = None;
        } else {
            return Err(CanwuError::new(
                ErrorCode::UnsupportedSnapshotVersion,
                format!(
                    "commitment format {} is unsupported; this engine writes format {COMMITMENT_FORMAT_VERSION}",
                    self.state.metadata.commitment_format_version
                ),
            ));
        }
        Ok(())
    }

    fn next_state_revision(&self) -> Result<u64, CanwuError> {
        self.state
            .counters
            .state_revision
            .checked_add(1)
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::IdentifierExhausted,
                    "authoritative state revision space is exhausted",
                )
            })
    }

    fn advance_state_revision(&mut self) -> Result<u64, CanwuError> {
        let next = self.next_state_revision()?;
        self.state.counters.state_revision = next;
        Ok(next)
    }

    #[must_use]
    pub fn snapshot(&self) -> SimulationSnapshot {
        let mut snapshot = self.checkpoint_state();
        snapshot.events = self.state.evidence.events.to_vec();
        snapshot.commands = self.state.evidence.commands.to_vec();
        snapshot.command_attempts = self.state.evidence.command_attempts.to_vec();
        snapshot.ingress = self.state.evidence.ingress.to_vec();
        snapshot.boundaries = self.state.evidence.boundaries.to_vec();
        snapshot.random_draws = self.state.evidence.random_draws.to_vec();
        snapshot
    }

    pub fn snapshot_json(&self) -> Result<String, CanwuError> {
        serde_json::to_string_pretty(&self.snapshot()).map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidSnapshot,
                format!("could not serialize snapshot: {error}"),
            )
        })
    }

    pub fn from_snapshot(mut snapshot: SimulationSnapshot) -> Result<Self, CanwuError> {
        if snapshot.snapshot_format_version != SNAPSHOT_FORMAT_VERSION
            || snapshot.engine_version != ENGINE_VERSION
        {
            return Err(CanwuError::new(
                ErrorCode::UnsupportedSnapshotVersion,
                format!(
                    "the typed snapshot loader accepts only engine {ENGINE_VERSION} format {SNAPSHOT_FORMAT_VERSION}; pre-8 formats are not supported"
                ),
            ));
        }
        validate_current_snapshot_contract(&snapshot, &RestoreCancel::never())?;
        scenario::validate_scenario_state_parts(
            &scenario::ScenarioStateParts {
                start_time: snapshot.now,
                entities: &snapshot.entities,
                world: &snapshot.world,
                knowledge: &snapshot.knowledge,
                domain_records: &snapshot.domain_records,
            },
            &RestoreCancel::never(),
        )?;
        let plugins = PluginRegistry::from_descriptors(snapshot.plugin_descriptors.clone())?;
        let (keyed_draws, mut knowledge_ledger) = validate_snapshot(&snapshot, &plugins)?;
        // The ledger validation rebuilt from the journal equals the decoded
        // one and shares its bodies with the journal; the runtime keeps it,
        // so each body is held once.
        knowledge_ledger.refresh_commitment();
        snapshot.knowledge.records = knowledge_ledger;
        let admitted_ingress: BTreeSet<_> = snapshot
            .boundaries
            .iter()
            .flat_map(|boundary| boundary.admitted_ingress.iter().copied())
            .collect();
        let cancelled_ingress: BTreeSet<_> = snapshot
            .ingress
            .iter()
            .filter_map(|record| match &record.payload {
                IngressPayload::PluginCancellation { cancelled, .. } => Some(*cancelled),
                _ => None,
            })
            .collect();
        let pending_ingress = snapshot
            .ingress
            .iter()
            .filter(|record| {
                !admitted_ingress.contains(&record.id)
                    && !cancelled_ingress.contains(&record.id)
                    && !matches!(record.payload, IngressPayload::PluginCancellation { .. })
            })
            .map(IngressQueueKey::from_record)
            .collect();
        // Validation built the index of the snapshot's initial scenario; the
        // restored runtime shares it.
        let initial_domain_record_indexes = snapshot.initial_record_index();
        // Nothing reads the snapshot's scenario after validation, so the
        // runtime takes it instead of copying it.
        let initial_scenario = Some(snapshot.initial_scenario.take().ok_or_else(|| {
            invalid_snapshot_error("format 9 validation requires an initial scenario")
        })?);
        let current_domain_record_versions = build_current_domain_record_versions(
            initial_scenario.as_ref(),
            snapshot.initial_time,
            &snapshot.boundaries,
            &snapshot.domain_records,
        )?;
        let mut evidence = RuntimeEvidence {
            archived: EvidenceCursor::default(),
            archived_boundary_head: None,
            archived_maintenance_root: None,
            archived_legacy_commands: false,
            archived_tracked_attempts: false,
            archived_unqueued_command_history: false,
            archived_command_requests: PersistentOrdMap::new(),
            archived_ingress_requests: PersistentOrdMap::new(),
            archived_decision_requests: PersistentOrdMap::new(),
            archived_decision_command_requests: PersistentOrdSet::new(),
            retired_command_requests: state::RetiredRequestIds::default(),
            events: std::mem::take(&mut snapshot.events).into(),
            commands: state::RetainedJournal::default(),
            command_attempts: state::RetainedJournal::default(),
            ingress: state::RetainedJournal::default(),
            command_index: state::CommandHistoryIndex::default(),
            boundaries: std::mem::take(&mut snapshot.boundaries).into(),
            random_draws: std::mem::take(&mut snapshot.random_draws).into(),
            archived_segment_headers: PersistentList::new(),
            archived_evidence_receipts: PersistentOrdMap::new(),
            keyed_draws: random::KeyedDrawLedger::default(),
            sealed_times: EvidenceTimeIndex::default(),
            pinned: continuation::PinnedEvidence::default(),
            continuation_base: None,
        };
        evidence.restore_command_history(
            std::mem::take(&mut snapshot.commands),
            std::mem::take(&mut snapshot.command_attempts),
            std::mem::take(&mut snapshot.ingress),
        );
        let mut simulation = Self::assemble_runtime(
            snapshot,
            plugins,
            initial_scenario,
            initial_domain_record_indexes,
            pending_ingress,
            cancelled_ingress,
            current_domain_record_versions,
            evidence,
            None,
        )?;
        simulation.state.scheduler.settled_boundaries =
            boundary_window::rebuild_settled_boundaries(
                &simulation.state.evidence,
                simulation.plugins.boundary_schedule_horizon(),
            )?;
        simulation.state.scheduler.record_changes = record_changes::RecordChangeIndex::rebuild(
            &simulation.state.evidence,
            simulation
                .state
                .metadata
                .run_configuration
                .record_change_window(),
            &simulation.plugins.record_change_kinds,
        );
        // Validation built the keyed-draw ledger from the full draw journal;
        // a restore builds it once.
        simulation.state.evidence.keyed_draws = keyed_draws;
        simulation.refresh_checkpoint_hash()?;
        Ok(simulation)
    }

    /// Assembles a runtime from validated snapshot state, the derived
    /// scheduler and provenance indexes, and its evidence. Shared by the
    /// snapshot and continuation-checkpoint restores. `record_store` is the
    /// store validation built from the snapshot's own records, if it kept it;
    /// without it the snapshot's records become the store.
    #[allow(clippy::too_many_arguments)]
    fn assemble_runtime(
        snapshot: SimulationSnapshot,
        plugins: PluginRegistry,
        initial_scenario: Option<Scenario>,
        initial_domain_record_indexes: Arc<InitialRecordIndex>,
        pending_ingress: BTreeSet<IngressQueueKey>,
        cancelled_ingress: BTreeSet<IngressId>,
        current_domain_record_versions: PersistentOrdMap<
            Arc<DomainRecordRef>,
            Arc<CurrentDomainRecordVersion>,
        >,
        evidence: RuntimeEvidence,
        record_store: Option<PersistentDomainRecordStore>,
    ) -> Result<Self, CanwuError> {
        Ok(Self {
            state: RuntimeState {
                current: RuntimeCurrentState {
                    entities: snapshot.entities.into_iter().collect(),
                    people: snapshot
                        .world
                        .people
                        .into_iter()
                        .map(|value| (value.id, Arc::new(value)))
                        .collect(),
                    person_availability: snapshot.person_availability.into_iter().collect(),
                    created_persons: snapshot.created_persons.into_iter().collect(),
                    letters: snapshot
                        .world
                        .letters
                        .into_iter()
                        .map(|value| (value.id, Arc::new(value)))
                        .collect(),
                    governments: snapshot
                        .world
                        .governments
                        .into_iter()
                        .map(|value| (value.id, value))
                        .collect(),
                    territories: snapshot
                        .world
                        .territories
                        .into_iter()
                        .map(|value| (value.id, value))
                        .collect(),
                    routes: snapshot
                        .world
                        .routes
                        .into_iter()
                        .map(|value| (value.id, value))
                        .collect(),
                    armies: snapshot
                        .world
                        .armies
                        .into_iter()
                        .map(|value| (value.id, Arc::new(value)))
                        .collect(),
                    knowledge: std::sync::Arc::new(snapshot.knowledge),
                    plugin_components: snapshot
                        .plugin_components
                        .into_iter()
                        .map(|record| {
                            (
                                Arc::new(component_key(
                                    &record.plugin,
                                    &record.state,
                                    &record.entity,
                                    &record.component,
                                )),
                                Arc::new(record),
                            )
                        })
                        .collect(),
                    domain_records: {
                        restore_stages::ended("runtime: move the state");
                        if let Some(store) = record_store {
                            drop(snapshot.domain_records);
                            restore_stages::ended("runtime: free the input's records");
                            store
                        } else {
                            let store = PersistentDomainRecordStore::from_records(
                                snapshot
                                    .domain_records
                                    .into_iter()
                                    .map(|record| (record.reference.clone(), record))
                                    .collect(),
                            )?;
                            restore_stages::ended("runtime: build the record store");
                            store
                        }
                    },
                    decisions: snapshot.decisions,
                    root_seed: snapshot.root_seed,
                    authority_root_seed: snapshot.authority_root_seed,
                    random_streams: snapshot
                        .random_streams
                        .into_iter()
                        .map(|state| (state.key.clone(), state))
                        .collect(),
                },
                scheduler: RuntimeScheduler {
                    initial_time: snapshot.initial_time,
                    now: snapshot.now,
                    actions: snapshot
                        .scheduled
                        .into_iter()
                        .map(|record| (record.key, Arc::new(record.action)))
                        .collect(),
                    pending_ingress: pending_ingress.into_iter().collect(),
                    cancelled_ingress: cancelled_ingress.into_iter().collect(),
                    transition_manifests: snapshot
                        .pending_transition_manifests
                        .into_iter()
                        .map(|manifest| (manifest.id(), manifest))
                        .collect(),
                    settled_boundaries: PersistentList::new(),
                    record_changes: record_changes::RecordChangeIndex::default(),
                },
                counters: RuntimeCounters {
                    next_event_id: snapshot.next_event_id,
                    next_command_id: snapshot.next_command_id,
                    next_command_attempt_id: snapshot.next_command_attempt_id,
                    next_ingress_id: snapshot.next_ingress_id,
                    next_boundary_id: snapshot.next_boundary_id,
                    next_random_draw_id: snapshot.next_random_draw_id,
                    next_knowledge_record_id: snapshot.next_knowledge_record_id,
                    next_schedule_sequence: snapshot.next_schedule_sequence,
                    next_correlation_id: snapshot.next_correlation_id,
                    next_decision_trace_id: snapshot.next_decision_trace_id,
                    next_person_id: snapshot.next_person_id,
                    state_revision: snapshot.state_revision,
                    admitted_attempt_count: snapshot.admitted_attempt_count,
                    admitted_command_count: snapshot.admitted_command_count,
                    admitted_event_count: snapshot.admitted_event_count,
                },
                metadata: RuntimeMetadata {
                    initial_scenario: initial_scenario.map(Arc::new),
                    initial_domain_record_indexes,
                    current_domain_record_versions,
                    run_manifest: snapshot.run_manifest.clone().ok_or_else(|| {
                        invalid_snapshot_error("snapshot is missing its run manifest")
                    })?,
                    run_manifest_hash: snapshot.run_manifest_hash.clone(),
                    run_configuration: snapshot.run_configuration.clone().ok_or_else(|| {
                        invalid_snapshot_error("snapshot is missing its run configuration")
                    })?,
                    checkpoint_hash: snapshot.checkpoint_hash.clone(),
                    commitment_format_version: snapshot.commitment_format_version,
                    commitment_roots: snapshot.commitment_roots.clone(),
                    commitment_cache: None,
                    plugin_registration_closed: snapshot.plugin_registration_closed,
                    replay_revision_format_version: snapshot.replay_revision_format_version,
                    rebound_seat: snapshot.rebound_seat.clone().map(Arc::new),
                },
                evidence,
            },
            schema: snapshot.schema,
            plugins,
            archive_attachment: Arc::new(ArchiveAttachment::detached()),
            sync_reaction_depth: 0,
            boundary_profiler: profile::BoundaryProfiler::default(),
        })
    }

    pub fn from_snapshot_json(json: &str) -> Result<Self, CanwuError> {
        let snapshot = deserialize_current_snapshot_json(json)?;
        Self::from_snapshot(snapshot)
    }

    pub fn from_snapshot_with_plugins(
        snapshot: SimulationSnapshot,
        plugins: &[&dyn SimulationPlugin],
    ) -> Result<Self, CanwuError> {
        let mut simulation = Self::from_snapshot(snapshot)?;
        for plugin in plugins {
            simulation.register_plugin(*plugin)?;
        }
        simulation.ensure_runtime_ready()?;
        Ok(simulation)
    }

    pub fn from_snapshot_json_with_plugins(
        json: &str,
        plugins: &[&dyn SimulationPlugin],
    ) -> Result<Self, CanwuError> {
        let snapshot = deserialize_current_snapshot_json(json)?;
        Self::from_snapshot_with_plugins(snapshot, plugins)
    }

    /// An independent copy of the run that shares the attached plugin archive
    /// provider and its object cache (one [`ArchiveAttachment`]). The copy is
    /// `Send`, so a host may advance, checkpoint, or save it on another
    /// thread.
    ///
    /// O(1): the copy shares current state and the retained journals with
    /// the run. While the fork and the original both hold the retained
    /// journals, the first append on either side copies them, so a save
    /// fork that outlives the original's next boundary moves that copy onto
    /// that boundary; a sealed run's retained tail keeps it small.
    #[must_use]
    pub fn fork(&self) -> Self {
        Self {
            state: self.state.clone(),
            schema: self.schema.clone(),
            plugins: self.plugins.clone(),
            archive_attachment: Arc::clone(&self.archive_attachment),
            sync_reaction_depth: 0,
            boundary_profiler: profile::BoundaryProfiler::default(),
        }
    }

    /// Attaches the caller-owned provider used to resolve package cold
    /// archives during normal command admission, boundary settlement, and
    /// detached queries. The provider is executable host context and is never
    /// serialized into a snapshot.
    ///
    /// The provider must be `Send + Sync`: [`Simulation::fork`] shares it,
    /// and a fork may move to another thread and read it there while the
    /// original keeps reading it on its own thread.
    ///
    /// Each call makes a new [`ArchiveAttachment`]: the new provider gets a
    /// new, empty [`ArchiveObjectCache`] at
    /// [`DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES`], so a cache never answers for
    /// another store. A cap set earlier with
    /// [`Self::set_archive_object_cache_bytes`] does not carry over. Forks
    /// made before the call keep the old attachment.
    pub fn set_plugin_archive_object_provider(
        &mut self,
        provider: Arc<dyn PluginArchiveObjectProvider + Send + Sync>,
    ) {
        self.archive_attachment = Arc::new(ArchiveAttachment::attached(provider));
    }

    /// A handle on the attached store's object cache and provider, or `None`
    /// with no store attached.
    #[must_use]
    pub fn archive_object_cache(&self) -> Option<ArchiveObjectCacheHandle> {
        self.archive_attachment
            .is_attached()
            .then(|| ArchiveObjectCacheHandle::new(Arc::clone(&self.archive_attachment)))
    }

    /// Sets the cap of the attachment's object cache, evicting down to it
    /// when it is lowered. The cap belongs to the attachment, so a fork's
    /// call changes its parent's cap too. It changes no state and no answer.
    pub fn set_archive_object_cache_bytes(&mut self, cap: u64) {
        self.archive_attachment.set_cache_cap_bytes(cap);
    }

    /// The pins of `archive`, as the archive's owner would collect them from
    /// a view of its own states at the run's committed cut, before anything
    /// is staged (see [`SimulationView::archive_pins`]).
    ///
    /// Fails with [`ErrorCode::InvalidInput`], naming the archive, when no
    /// active plugin owns it; a participant handler's error is returned as
    /// it is.
    pub fn archive_pins(&self, archive: &str) -> Result<ArchivePinSet, CanwuError> {
        let Some(owner) = self.plugins.archive_pin_owners.get(archive) else {
            return Err(CanwuError::new(
                ErrorCode::InvalidInput,
                format!("archive {archive} has no active owner plugin"),
            ));
        };
        let reads = archive_pins::owned_state_reads(&self.plugins.state_owners, owner);
        let reader = format!("{owner}.archive_pins");
        self.owner_plugin_view(owner, &reader, &reads)
            .archive_pins(archive)
    }

    /// Every (participant plugin, archive) pair whose archive's owner plugin
    /// is not registered: targets that are accepted and never called. It is
    /// computed from the registered descriptors when called; a misspelled
    /// owner plugin name shows up here.
    #[must_use]
    pub fn unowned_archive_pin_targets(&self) -> BTreeSet<(String, String)> {
        archive_pins::unowned_archive_pin_targets(&self.plugins.descriptors)
    }

    /// Loads one package-owned archive object from the currently attached host
    /// provider. Callers must authenticate returned bytes against a committed
    /// package archive root before treating them as authoritative.
    pub fn plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        self.archive_attachment
            .provider()
            .load_plugin_archive_object(namespace, object_id)
    }

    /// `profile` is the recorder of the boundary being settled, when the
    /// command is admitted by a profiled boundary; a plugin command handler is
    /// timed into it.
    fn prepare_command(
        &self,
        envelope: &CommandEnvelope,
        context: &CommandContext,
        mut profile: Option<&mut profile::BoundaryProfileRecorder>,
    ) -> Result<PreparedCommand, CanwuError> {
        match &envelope.command {
            Command::OrderMovement {
                subject,
                destination,
                cargo,
            } => {
                let Some(actor) = decision_actor(&context.authority) else {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidAuthority,
                        "movement commands require an accountable actor origin",
                    ));
                };
                let person = self.state.current.people.get(&actor).ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::ActorNotFound,
                        format!("actor {actor} was not found"),
                    )
                    .with_entity(EntityRef::Person(actor))
                })?;
                if context
                    .authority
                    .command_subject
                    .as_ref()
                    .is_some_and(|bound| bound != subject)
                {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidAuthority,
                        "command subject does not match the movement subject",
                    )
                    .with_entity(subject.clone()));
                }
                if !self.state.current.territories.contains_key(destination) {
                    return Err(CanwuError::new(
                        ErrorCode::DestinationNotFound,
                        format!("destination {destination} was not found"),
                    )
                    .with_entity(EntityRef::Territory(*destination)));
                }
                if cargo.windows(2).any(|pair| pair[0] >= pair[1]) {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        "movement cargo IDs must be sorted and unique",
                    ));
                }
                match subject {
                    EntityRef::Army(army) => {
                        if !cargo.is_empty() {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidPayload,
                                "army movement does not accept letter cargo yet",
                            ));
                        }
                        let army_state = self.state.current.armies.get(army).ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::ArmyNotFound,
                                format!("army {army} was not found"),
                            )
                            .with_entity(EntityRef::Army(*army))
                        })?;
                        if army_state.commander != person.id {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidAuthority,
                                format!("{} does not command {}", person.name, army_state.name),
                            )
                            .with_entity(EntityRef::Person(person.id))
                            .with_entity(EntityRef::Army(*army)));
                        }
                        if army_state.transit.is_some() {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidAuthority,
                                format!("{} is already moving", army_state.name),
                            )
                            .with_entity(EntityRef::Army(*army)));
                        }
                        let arrival_at =
                            self.movement_arrival_time(army_state.location, *destination)?;
                        Ok(PreparedCommand::ArmyMovement {
                            army: *army,
                            actor,
                            from: army_state.location,
                            destination: *destination,
                            arrival_at,
                        })
                    }
                    EntityRef::Person(person_id) => {
                        if *person_id != actor
                            || context
                                .authority
                                .command_subject
                                .as_ref()
                                .is_some_and(|subject| subject != &EntityRef::Person(*person_id))
                        {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidAuthority,
                                "self-directed movement must bind the actor to the person subject",
                            )
                            .with_entity(EntityRef::Person(*person_id)));
                        }
                        let person_state =
                            self.state.current.people.get(person_id).ok_or_else(|| {
                                CanwuError::new(
                                    ErrorCode::EntityNotFound,
                                    format!("person {person_id} was not found"),
                                )
                                .with_entity(EntityRef::Person(*person_id))
                            })?;
                        if person_state.transit.is_some() {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidAuthority,
                                format!("person {person_id} is already moving"),
                            )
                            .with_entity(EntityRef::Person(*person_id)));
                        }
                        for letter_id in cargo {
                            let letter =
                                self.state.current.letters.get(letter_id).ok_or_else(|| {
                                    CanwuError::new(
                                        ErrorCode::EntityNotFound,
                                        format!("letter {letter_id} was not found"),
                                    )
                                    .with_entity(
                                        EntityRef::Resource(ResourceId::new(letter_id.get())),
                                    )
                                })?;
                            if letter.status != LetterStatus::HeldByPerson
                                || letter.carrier != Some(*person_id)
                                || !self.state.current.people.contains_key(&letter.sender)
                                || !self.state.current.people.contains_key(&letter.recipient)
                            {
                                return Err(CanwuError::new(
                                    ErrorCode::InvalidAuthority,
                                    format!("letter {letter_id} is not held by the moving person"),
                                )
                                .with_entity(EntityRef::Resource(ResourceId::new(
                                    letter_id.get(),
                                ))));
                            }
                        }
                        let arrival_at = self
                            .movement_arrival_time(person_state.current_location, *destination)?;
                        Ok(PreparedCommand::MovePerson {
                            person: *person_id,
                            from: person_state.current_location,
                            destination: *destination,
                            cargo: cargo.clone(),
                            arrival_at,
                        })
                    }
                    _ => Err(CanwuError::new(
                        ErrorCode::InvalidAuthority,
                        "only army and person subjects support built-in movement",
                    )
                    .with_entity(subject.clone())),
                }
            }
            Command::DebugSetArmyMorale { army, morale } => {
                if envelope.issuer != Issuer::Debug {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidAuthority,
                        "debug state edits require the explicit debug issuer",
                    ));
                }
                if *morale > 100 {
                    return Err(CanwuError::new(
                        ErrorCode::ValueOutOfRange,
                        "army morale must be between 0 and 100",
                    ));
                }
                let old_morale = self.state.current.armies.get(army).map_or_else(
                    || {
                        Err(CanwuError::new(
                            ErrorCode::ArmyNotFound,
                            format!("army {army} was not found"),
                        ))
                    },
                    |army_state| Ok(army_state.morale),
                )?;
                Ok(PreparedCommand::DebugMorale {
                    army: *army,
                    old_morale,
                    new_morale: *morale,
                })
            }
            Command::Plugin {
                plugin,
                command,
                payload,
            } => {
                let registered = self
                    .plugins
                    .commands
                    .get(&(plugin.clone(), command.clone()))
                    .ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::PluginCommandNotFound,
                            format!("plugin command {plugin}.{command} is not registered"),
                        )
                    })?;
                let handler = registered.handler;
                let descriptor = registered.descriptor.clone();
                descriptor.payload_schema.validate(payload)?;
                let reader = format!("{plugin}.{command}");
                let handler_started = profile::handler_started(profile.as_deref_mut());
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    handler(
                        &self.owner_plugin_view(plugin, &reader, &descriptor.reads),
                        context,
                        payload,
                    )
                }));
                profile::record_handler(
                    profile,
                    handler_started,
                    BoundaryHandlerKind::CommandHandler,
                    None,
                    plugin,
                    command,
                );
                let directives = outcome.map_err(|_| {
                    CanwuError::new(
                        ErrorCode::PluginPanicked,
                        format!("plugin command {plugin}.{command} panicked"),
                    )
                })??;
                validate_directives_with_context(
                    &RuntimeValidationContext::new(&self.state),
                    plugin,
                    &descriptor.writes,
                    &self.plugins.state_owners,
                    &self.plugins.record_schemas,
                    &directives,
                )?;
                Ok(PreparedCommand::Plugin {
                    plugin: plugin.clone(),
                    directives,
                    allowed_writes: descriptor.writes,
                })
            }
        }
    }

    fn movement_arrival_time(
        &self,
        from: TerritoryId,
        to: TerritoryId,
    ) -> Result<SimTime, CanwuError> {
        let travel_minutes = if from == to {
            1
        } else {
            self.state
                .current
                .routes
                .values()
                .find(|route| route.connects(from, to))
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::NoRoute,
                        format!("no direct route connects territory {from} to {to}"),
                    )
                })?
                .travel_minutes
        };
        if travel_minutes <= 0 {
            return Err(CanwuError::new(
                ErrorCode::InvalidDuration,
                "movement route duration must be positive",
            ));
        }
        self.state
            .scheduler
            .now
            .checked_add(SimDuration::minutes(travel_minutes))
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidDuration,
                    "movement arrival time exceeds the supported range",
                )
            })
    }

    fn apply_prepared(
        &mut self,
        prepared: PreparedCommand,
        command_id: CommandId,
        correlation_id: u64,
    ) -> Result<(), CanwuError> {
        match prepared {
            PreparedCommand::ArmyMovement {
                army,
                actor,
                from,
                destination,
                arrival_at,
            } => {
                let army_state = self
                    .state
                    .current
                    .armies
                    .get_mut(&army)
                    .map(Arc::make_mut)
                    .ok_or_else(|| {
                        CanwuError::new(ErrorCode::ArmyNotFound, "validated army disappeared")
                    })?;
                army_state.transit = Some(TransitState {
                    from,
                    to: destination,
                    departed_at: self.state.scheduler.now,
                    arrives_at: arrival_at,
                });
                let event = self.emit(
                    MoveOrdered {
                        army,
                        from,
                        to: destination,
                        arrival_at,
                    }
                    .into_kind(),
                    vec![
                        EntityRef::Army(army),
                        EntityRef::Person(actor),
                        EntityRef::Territory(from),
                        EntityRef::Territory(destination),
                    ],
                    format!("Army {army} was ordered from {from} to {destination}"),
                    Some(CauseRef::Command(command_id)),
                    correlation_id,
                )?;
                self.schedule_at(
                    arrival_at,
                    ScheduledAction::ArmyArrival {
                        army,
                        destination,
                        order_event: event,
                        correlation_id,
                    },
                )?;
            }
            PreparedCommand::MovePerson {
                person,
                from,
                destination,
                cargo,
                arrival_at,
            } => {
                self.invalidate_commitments(CommitmentDomains::WORLD);
                let person_state = self
                    .state
                    .current
                    .people
                    .get_mut(&person)
                    .map(Arc::make_mut)
                    .ok_or_else(|| {
                        CanwuError::new(ErrorCode::EntityNotFound, "validated person disappeared")
                    })?;
                person_state.transit = Some(PersonTransitState {
                    from,
                    to: destination,
                    departed_at: self.state.scheduler.now,
                    arrives_at: arrival_at,
                });
                for letter_id in &cargo {
                    let letter = self
                        .state
                        .current
                        .letters
                        .get_mut(letter_id)
                        .map(Arc::make_mut)
                        .ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::EntityNotFound,
                                "validated letter disappeared",
                            )
                        })?;
                    letter.status = LetterStatus::InTransit;
                    letter.carrier = Some(person);
                    letter.location = None;
                }
                let event = self.emit(
                    PersonMoveOrdered {
                        person,
                        from,
                        to: destination,
                        arrival_at,
                    }
                    .into_kind(),
                    std::iter::once(EntityRef::Person(person))
                        .chain(
                            cargo
                                .iter()
                                .copied()
                                .map(|id| EntityRef::Resource(ResourceId::new(id.get()))),
                        )
                        .chain([
                            EntityRef::Territory(from),
                            EntityRef::Territory(destination),
                        ])
                        .collect(),
                    format!("Person {person} was ordered from {from} to {destination}"),
                    Some(CauseRef::Command(command_id)),
                    correlation_id,
                )?;
                self.schedule_at(
                    arrival_at,
                    ScheduledAction::PersonArrival {
                        person,
                        destination,
                        order_event: event,
                        cargo,
                        correlation_id,
                    },
                )?;
            }
            PreparedCommand::DebugMorale {
                army,
                old_morale,
                new_morale,
            } => {
                self.state
                    .current
                    .armies
                    .get_mut(&army)
                    .map(Arc::make_mut)
                    .ok_or_else(|| {
                        CanwuError::new(ErrorCode::ArmyNotFound, "validated army disappeared")
                    })?
                    .morale = new_morale;
                self.emit(
                    DebugFieldChanged {
                        entity: EntityRef::Army(army),
                        field: "morale".to_owned(),
                        old_value: old_morale.to_string(),
                        new_value: new_morale.to_string(),
                    }
                    .into_kind(),
                    vec![EntityRef::Army(army)],
                    format!(
                        "Debug command changed army {army} morale {old_morale} -> {new_morale}"
                    ),
                    Some(CauseRef::Command(command_id)),
                    correlation_id,
                )?;
            }
            PreparedCommand::Plugin {
                plugin,
                directives,
                allowed_writes,
            } => {
                self.apply_directives(
                    &plugin,
                    directives,
                    &allowed_writes,
                    &CauseRef::Command(command_id),
                    correlation_id,
                )?;
            }
        }
        Ok(())
    }
}

enum PreparedCommand {
    ArmyMovement {
        army: ArmyId,
        actor: PersonId,
        from: TerritoryId,
        destination: TerritoryId,
        arrival_at: SimTime,
    },
    MovePerson {
        person: PersonId,
        from: TerritoryId,
        destination: TerritoryId,
        cargo: Vec<LetterId>,
        arrival_at: SimTime,
    },
    DebugMorale {
        army: ArmyId,
        old_morale: u16,
        new_morale: u16,
    },
    Plugin {
        plugin: String,
        directives: Vec<SystemDirective>,
        allowed_writes: Vec<StateKey>,
    },
}

impl PreparedCommand {
    fn commitment_invalidation(&self) -> CommitmentDomains {
        match self {
            Self::ArmyMovement { .. } => {
                CommitmentDomains::WORLD
                    | CommitmentDomains::KNOWLEDGE
                    | CommitmentDomains::PLUGIN_COMPONENTS
                    | CommitmentDomains::SCHEDULER
            }
            Self::MovePerson { .. } => CommitmentDomains::WORLD | CommitmentDomains::SCHEDULER,
            Self::DebugMorale { .. } => {
                CommitmentDomains::WORLD
                    | CommitmentDomains::PLUGIN_COMPONENTS
                    | CommitmentDomains::SCHEDULER
            }
            Self::Plugin { .. } => {
                CommitmentDomains::PLUGIN_COMPONENTS | CommitmentDomains::SCHEDULER
            }
        }
    }
}

fn validate_directives(
    plugin: &str,
    allowed_writes: &[StateKey],
    state_owners: &BTreeMap<StateKey, String>,
    record_schemas: &records::DomainRecordSchemas,
    entity_exists: &dyn Fn(&EntityRef) -> bool,
    directives: &[SystemDirective],
) -> Result<(), CanwuError> {
    for directive in directives {
        match directive {
            SystemDirective::SetComponent {
                state,
                entity,
                component,
                ..
            } => {
                if component.trim().is_empty() || component != component.trim() {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        "plugin component name must be non-empty and canonical",
                    ));
                }
                if !allowed_writes.contains(state) {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        format!(
                            "plugin {plugin} did not declare write access to {}.{}",
                            state.namespace, state.name
                        ),
                    ));
                }
                if state_owners.get(state).is_none_or(|owner| owner != plugin) {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        format!(
                            "plugin {plugin} does not own state {}.{}",
                            state.namespace, state.name
                        ),
                    ));
                }
                if is_domain_record_state(record_schemas, state) {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        "domain record state cannot be written as an immediate component",
                    ));
                }
                if !entity_exists(entity) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!("plugin {plugin} targeted missing entity {entity}"),
                    )
                    .with_entity(entity.clone()));
                }
            }
            SystemDirective::Emit { event_type, .. }
                if event_type.trim().is_empty() || event_type != event_type.trim() =>
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPayload,
                    "plugin event type must be non-empty and canonical",
                ));
            }
            SystemDirective::Emit { affected, .. }
                if affected.iter().any(|entity| !entity_exists(entity)) =>
            {
                return Err(CanwuError::new(
                    ErrorCode::EntityNotFound,
                    format!("plugin {plugin} emitted an event for a missing entity"),
                ));
            }
            SystemDirective::Schedule { after, directive } => {
                if *after <= SimDuration::ZERO {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidDuration,
                        "plugin systems must schedule work strictly in the future",
                    ));
                }
                // Ingress issued by a scheduled action would carry its cause
                // but not its issue time, so no load could check it against
                // the action that issued it. `EnqueuePluginIngress` takes its
                // own delay instead.
                if schedules_plugin_ingress(directive) {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        "a scheduled directive cannot enqueue plugin ingress; give EnqueuePluginIngress its own delay",
                    ));
                }
                validate_directives(
                    plugin,
                    allowed_writes,
                    state_owners,
                    record_schemas,
                    entity_exists,
                    std::slice::from_ref(directive),
                )?;
            }
            SystemDirective::EnqueuePluginIngress {
                after,
                packet_type,
                affected,
                ..
            } => {
                if packet_type.trim().is_empty() || packet_type != packet_type.trim() {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        "plugin ingress type must be non-empty and canonical",
                    ));
                }
                if *after < SimDuration::ZERO {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidDuration,
                        "plugin command ingress delay cannot be negative",
                    ));
                }
                if affected.iter().any(|entity| !entity_exists(entity)) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!("plugin {plugin} queued ingress for a missing entity"),
                    ));
                }
            }
            SystemDirective::Emit { .. } => {}
        }
    }
    Ok(())
}

fn resolve_command_authority(envelope: &CommandEnvelope) -> Result<CommandAuthority, CanwuError> {
    if let Some(authority) = &envelope.authority {
        return Ok(authority.clone());
    }
    match &envelope.issuer {
        Issuer::Actor(actor) => Ok(CommandAuthority::for_actor(*actor)),
        Issuer::Debug => Ok(CommandAuthority::no_responsible_actor("debug-command")),
        Issuer::System(system) => Ok(CommandAuthority::no_responsible_actor(format!(
            "system:{system}"
        ))),
        Issuer::Human(_)
        | Issuer::Ai(_)
        | Issuer::Institution(_)
        | Issuer::Replay(_)
        | Issuer::Experiment(_) => Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "typed command origins require an explicit authority context",
        )),
    }
}

/// Checks a command's origin and authority against the run policy.
/// `seat_binding` is the seat binding in force when the command is admitted:
/// the configuration's own binding, or the binding of the last seat rebinding
/// applied before.
fn validate_command_ingress_policy(
    run_configuration: &RunConfigurationSnapshot,
    seat_binding: Option<&SeatBinding>,
    issuer: &Issuer,
    authority: &CommandAuthority,
    admission: CommandAdmission,
    entity_exists: &dyn Fn(&EntityRef) -> bool,
) -> Result<(), CanwuError> {
    let CommandAdmission {
        request_id,
        expected_revision,
        expected_time,
        revision_before: current_revision,
        ingress,
    } = admission;
    if request_id.is_some_and(|id| id.get() == 0) {
        return Err(ingress::zero_command_request_id_error());
    }
    if let Some(expected) = expected_revision
        && expected != current_revision
    {
        return Err(CanwuError::new(
            ErrorCode::SimulationRevisionConflict,
            format!(
                "command expected revision {expected}, but simulation is at revision {current_revision}"
            ),
        ));
    }
    validate_command_authority(authority, entity_exists)?;
    if matches!(issuer, Issuer::Replay(_)) != (ingress == CommandIngress::FrozenReplay) {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "replay command origins are valid only for frozen replay ingress",
        ));
    }

    let RunConfigurationSnapshot::Declared(configuration) = run_configuration else {
        return Ok(());
    };
    if ingress == CommandIngress::LegacyDirect {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "declared runs require tracked request or frozen replay ingress",
        ));
    }
    let external = !matches!(issuer, Issuer::System(_));
    if configuration.require_idempotency_keys && external && request_id.is_none() {
        return Err(CanwuError::new(
            ErrorCode::MissingIdempotencyKey,
            "this run requires a stable command request ID",
        ));
    }
    if configuration.require_idempotency_keys && external && expected_revision.is_none() {
        return Err(CanwuError::new(
            ErrorCode::SimulationRevisionConflict,
            "this run requires an expected command revision",
        ));
    }
    if configuration.interaction == InteractionPolicy::ReadOnly
        && !matches!(issuer, Issuer::Replay(_) | Issuer::System(_))
    {
        return Err(CanwuError::new(
            ErrorCode::InteractionReadOnly,
            "the run interaction policy rejects newly authored authoritative commands",
        ));
    }
    if external && expected_time.is_none() {
        return Err(CanwuError::new(
            ErrorCode::SimulationTimeConflict,
            "declared external commands require an expected simulation time",
        ));
    }

    match issuer {
        Issuer::Actor(_) => Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "declared runs require a typed human, AI, institution, replay, experiment, debug, or system origin",
        )),
        Issuer::Human(controller) => {
            let Some(binding) = seat_binding else {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "human commands require the run's exact seat binding",
                ));
            };
            if configuration.controller != ControllerPolicy::HumanRoleBound
                || controller != &binding.controller_id
                || authority.seat_id.as_deref() != Some(binding.seat_id.as_str())
                || authority.permission_profile_id.as_deref()
                    != Some(binding.permission_profile_id.as_str())
                || !authority_matches_seat_binding(configuration.seat, binding, authority)
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "human command origin does not match the active controller, seat binding, and permission profile",
                ));
            }
            Ok(())
        }
        Issuer::Ai(controller) | Issuer::Institution(controller) => {
            if !canonical_text(controller)
                || matches!(
                    authority.decision_origin,
                    DecisionOrigin::NoResponsibleActor { .. }
                )
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "AI and institutional commands require a canonical controller and responsible decision origin",
                ));
            }
            Ok(())
        }
        Issuer::Replay(source) => {
            if !canonical_text(source)
                || ingress != CommandIngress::FrozenReplay
                || configuration.purpose != RunPurpose::Replay
                || configuration.controller != ControllerPolicy::ReplayController
                || configuration.interaction != InteractionPolicy::ReadOnly
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "replay command sources require a replay-purpose, replay-controller, read-only run",
                ));
            }
            if let Some(binding) = seat_binding
                && (source != &binding.controller_id
                    || authority.seat_id.as_deref() != Some(binding.seat_id.as_str())
                    || authority.permission_profile_id.as_deref()
                        != Some(binding.permission_profile_id.as_str())
                    || !authority_matches_seat_binding(configuration.seat, binding, authority))
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "frozen replay input does not match its recorded controller and seat binding",
                ));
            }
            Ok(())
        }
        Issuer::Experiment(intervention) => {
            if configuration.interaction != InteractionPolicy::VersionedExperiment
                || !configuration.declared_interventions.contains(intervention)
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "experiment commands must name an intervention declared by the run",
                ));
            }
            Ok(())
        }
        Issuer::Debug => {
            if !configuration.diagnostic_commands_enabled {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "debug command authority is disabled by the run configuration",
                ));
            }
            Ok(())
        }
        Issuer::System(system) => {
            if !canonical_text(system)
                || !matches!(
                    authority.decision_origin,
                    DecisionOrigin::NoResponsibleActor { .. }
                )
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "system commands require a canonical system ID and typed no-responsible-actor origin",
                ));
            }
            Ok(())
        }
    }
}

fn validate_command_authority(
    authority: &CommandAuthority,
    entity_exists: &dyn Fn(&EntityRef) -> bool,
) -> Result<(), CanwuError> {
    if authority
        .seat_id
        .as_ref()
        .is_some_and(|value| !canonical_text(value))
        || authority
            .permission_profile_id
            .as_ref()
            .is_some_and(|value| !canonical_text(value))
        || authority.seat_id.is_some() != authority.permission_profile_id.is_some()
        || authority
            .command_subject
            .as_ref()
            .is_some_and(|entity| !entity_exists(entity))
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "command authority contains an invalid seat, permission profile, or subject",
        ));
    }
    match &authority.decision_origin {
        DecisionOrigin::Actor { actor } => {
            if !entity_exists(&EntityRef::Person(*actor)) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "command decision origin references a missing actor",
                ));
            }
        }
        DecisionOrigin::Institution {
            institution,
            responsible_actor,
        } => {
            if !entity_exists(institution)
                || responsible_actor.is_some_and(|actor| !entity_exists(&EntityRef::Person(actor)))
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "command decision origin references a missing institution or actor",
                ));
            }
        }
        DecisionOrigin::Council { council_id } if !canonical_text(council_id) => {
            return Err(CanwuError::new(
                ErrorCode::InvalidAuthority,
                "command council origin requires a canonical ID",
            ));
        }
        DecisionOrigin::NoResponsibleActor { reason } if !canonical_text(reason) => {
            return Err(CanwuError::new(
                ErrorCode::InvalidAuthority,
                "no-responsible-actor origins require a canonical reason",
            ));
        }
        DecisionOrigin::Council { .. } | DecisionOrigin::NoResponsibleActor { .. } => {}
    }
    Ok(())
}

fn authority_matches_seat_binding(
    seat: SeatPolicy,
    binding: &SeatBinding,
    authority: &CommandAuthority,
) -> bool {
    match (seat, &authority.decision_origin) {
        (SeatPolicy::CharacterBound, DecisionOrigin::Actor { actor }) => {
            binding.actor == Some(*actor) && binding.institution.is_none()
        }
        (
            SeatPolicy::InstitutionBound,
            DecisionOrigin::Institution {
                institution,
                responsible_actor,
            },
        ) => {
            binding.institution.as_ref() == Some(institution)
                && binding
                    .actor
                    .is_none_or(|actor| Some(actor) == *responsible_actor)
        }
        (SeatPolicy::ObserverSeat | SeatPolicy::AdvisorSeat, origin) => {
            let actor_matches = binding.actor.is_none_or(
                |expected| matches!(origin, DecisionOrigin::Actor { actor } if *actor == expected),
            );
            let institution_matches = binding.institution.as_ref().is_none_or(|expected| {
                matches!(
                    origin,
                    DecisionOrigin::Institution { institution, .. } if institution == expected
                )
            });
            actor_matches && institution_matches
        }
        _ => false,
    }
}

const fn decision_actor(authority: &CommandAuthority) -> Option<PersonId> {
    match &authority.decision_origin {
        DecisionOrigin::Actor { actor } => Some(*actor),
        DecisionOrigin::Institution {
            responsible_actor, ..
        } => *responsible_actor,
        DecisionOrigin::Council { .. } | DecisionOrigin::NoResponsibleActor { .. } => None,
    }
}

const fn is_expected_command_rejection(code: &ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::ActorNotFound
            | ErrorCode::ArmyNotFound
            | ErrorCode::DestinationNotFound
            | ErrorCode::EntityNotFound
            | ErrorCode::IdempotencyConflict
            | ErrorCode::InteractionReadOnly
            | ErrorCode::InvalidAuthority
            | ErrorCode::InvalidDuration
            | ErrorCode::InvalidPayload
            | ErrorCode::IssuerUnavailable
            | ErrorCode::MissingIdempotencyKey
            | ErrorCode::MixedCommandIngress
            | ErrorCode::NoRoute
            | ErrorCode::PluginCommandNotFound
            | ErrorCode::RecordChangeWindowExceeded
            | ErrorCode::SimulationRevisionConflict
            | ErrorCode::SimulationTimeConflict
            | ErrorCode::ValueOutOfRange
    )
}

fn canonical_text(value: &str) -> bool {
    !value.is_empty() && value == value.trim()
}

fn component_key(
    plugin: &str,
    state: &StateKey,
    entity: &EntityRef,
    component: &str,
) -> PluginComponentKey {
    PluginComponentKey {
        plugin: plugin.to_owned(),
        state: state.clone(),
        entity: entity.clone(),
        component: component.to_owned(),
    }
}

fn record_change_affected_entities(change: &DomainRecordChange) -> Vec<EntityRef> {
    (change.current.class == DomainRecordClass::Entity)
        .then(|| EntityRef::Domain(change.current.reference.clone()))
        .into_iter()
        .collect()
}

fn is_domain_record_state(schemas: &records::DomainRecordSchemas, state: &StateKey) -> bool {
    schemas.contains_key(&DomainRecordKind::new(&state.namespace, &state.name))
}

fn snapshot_command_attempt_preflight_error(
    snapshot: &SimulationSnapshot,
    seat_binding: Option<&SeatBinding>,
    attempt: &CommandAttemptRecord,
    history: &DomainRecordHistory,
    cut: DomainHistoryCut,
) -> Option<CanwuError> {
    let authority = match resolve_command_authority(&attempt.envelope) {
        Ok(authority) => authority,
        Err(error) => return Some(error),
    };
    let Some(run_configuration) = snapshot.run_configuration.as_ref() else {
        return Some(invalid_snapshot_error(
            "snapshot run configuration is required before command attempts",
        ));
    };
    if let Err(error) = validate_command_ingress_policy(
        run_configuration,
        seat_binding,
        &attempt.envelope.issuer,
        &authority,
        CommandAdmission {
            request_id: attempt.request_id,
            expected_revision: attempt.expected_revision,
            expected_time: attempt.envelope.expected_time,
            revision_before: attempt.revision_before,
            ingress: attempt.ingress,
        },
        &|entity| snapshot_entity_exists_in_history(snapshot, history, cut, entity),
    ) {
        return Some(error);
    }
    attempt.envelope.expected_time.and_then(|expected_time| {
        (expected_time != attempt.at).then(|| {
            CanwuError::new(
                ErrorCode::SimulationTimeConflict,
                format!(
                    "command expected time {expected_time}, but simulation is at {}",
                    attempt.at
                ),
            )
        })
    })
}

fn invalid_snapshot_error(message: impl Into<String>) -> CanwuError {
    CanwuError::new(ErrorCode::InvalidSnapshot, message)
}

fn invalid_snapshot<T>(message: impl Into<String>) -> Result<T, CanwuError> {
    Err(invalid_snapshot_error(message))
}

#[cfg(test)]
mod tests;
