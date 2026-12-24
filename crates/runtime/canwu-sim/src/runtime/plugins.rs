use super::archive_pins;
use super::knowledge::{
    KnowledgeLimitsV1, KnowledgePublicationReservation, KnowledgePublicationReservations,
    PluginKnowledgeSchema, knowledge_publication_reservations_fit, validate_schema_set,
};
use super::maintenance::{
    OwnerAuthorizedMaintenanceRequest, OwnerAuthorizedParticipantDraft,
    OwnerAuthorizedParticipantRole,
};
use super::records::DomainRecordSchema;
use super::restore_cancel::RestoreCancel;
use super::{
    ArchiveReachabilityManifest, BoundaryPhase, BoundarySystemContract, BoundarySystemHandler,
    BoundaryWriteStage, CORE_STATE_NAMESPACE, CanwuError, CommandContext, DomainRecord, EntityRef,
    ErrorCode, IngressClass, PluginArchiveRetention, PluginIngressDescriptor, PluginIngressPermit,
    RandomStreamKey, ReservationRef, SchemaRegistry, SimDuration, SimEvent, SimulationView,
    StateKey, StateVisibility, SystemCadence, SystemContract, TypeSchema, boundary_write_stage,
    canonical_hash, canonical_text, invalid_snapshot, invalid_snapshot_error, is_canonical_hash,
    is_domain_record_state, knowledge, records, validate_type_schema,
};
use canwu_event::EventAudience;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadValueType {
    Null,
    Boolean,
    Integer,
    String,
    Object,
    Array,
}

impl PayloadValueType {
    fn matches(&self, value: &Value) -> bool {
        match self {
            Self::Null => value.is_null(),
            Self::Boolean => value.is_boolean(),
            Self::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
            Self::String => value.is_string(),
            Self::Object => value.is_object(),
            Self::Array => value.is_array(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PayloadProperty {
    pub value_type: PayloadValueType,
    pub required: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PayloadSchema {
    Any,
    Null,
    Boolean,
    Integer,
    String,
    Object {
        properties: BTreeMap<String, PayloadProperty>,
        allow_additional: bool,
    },
}

impl PayloadSchema {
    pub(super) fn validate(&self, value: &Value) -> Result<(), CanwuError> {
        let scalar_matches = match self {
            Self::Any => return Ok(()),
            Self::Null => value.is_null(),
            Self::Boolean => value.is_boolean(),
            Self::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
            Self::String => value.is_string(),
            Self::Object {
                properties,
                allow_additional,
            } => {
                let Some(object) = value.as_object() else {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        "plugin command payload must be an object",
                    ));
                };
                for (name, property) in properties {
                    match object.get(name) {
                        Some(field) if !property.value_type.matches(field) => {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidPayload,
                                format!("payload field {name} has the wrong type"),
                            ));
                        }
                        None if property.required => {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidPayload,
                                format!("payload field {name} is required"),
                            ));
                        }
                        Some(_) | None => {}
                    }
                }
                if !allow_additional && object.keys().any(|name| !properties.contains_key(name)) {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        "plugin command payload contains an undeclared field",
                    ));
                }
                return Ok(());
            }
        };
        if scalar_matches {
            Ok(())
        } else {
            Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                "plugin command payload does not match its declared schema",
            ))
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PluginActionDescriptor {
    pub name: String,
    pub description: String,
    pub payload_schema: PayloadSchema,
    pub reads: Vec<StateKey>,
    pub writes: Vec<StateKey>,
}

pub const PLUGIN_DESCRIPTOR_FORMAT_VERSION: u32 = 1;

/// Declares that a plugin must participate when a target namespace is retired
/// through owner-authorized maintenance. The declaration is persisted in the
/// plugin descriptor, so replay and restore cannot silently omit a dependent
/// owner.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceDependencyResolverDescriptor {
    pub target_namespace: String,
}

/// Declaratively binds the retained archive root of an internal ingress to
/// one or more payload fields. The kernel can therefore reject a forged or
/// mismatched restored packet without knowing the plugin's archive format.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginArchiveRetentionBinding {
    pub packet_type: String,
    pub namespace: String,
    pub object_id_json_pointers: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PluginDescriptor {
    /// Explicit descriptor wire version. Missing on a 0.7 descriptor and
    /// therefore decoded as zero so Format 8 rejects it before activation.
    #[serde(default = "missing_descriptor_format")]
    pub descriptor_format: u32,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub semantic_hash: String,
    /// Declarative visibility policies for emitted plugin event types.
    /// Unlisted event types are private to player-facing projections.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub event_audiences: BTreeMap<String, EventAudience>,
    pub systems: Vec<SystemContract>,
    #[serde(default)]
    pub boundary_systems: Vec<BoundarySystemContract>,
    pub commands: Vec<PluginActionDescriptor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ingress: Vec<PluginIngressDescriptor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub internal_ingress: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive_retention_bindings: Vec<PluginArchiveRetentionBinding>,
    pub schema_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record_schemas: Vec<DomainRecordSchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge_schemas: Vec<PluginKnowledgeSchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maintenance_dependency_resolvers: Vec<MaintenanceDependencyResolverDescriptor>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub owner_authorized_maintenance_participant: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archive_reachability_participant: bool,
    /// The share of every boundary's knowledge publication budget held for
    /// this plugin's systems
    /// ([`PluginRegistrar::reserve_knowledge_publication`]). Omitted from the
    /// wire, and so from the descriptor's bytes, when the plugin holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge_publication_reservation: Option<KnowledgePublicationReservation>,
    /// The archive this plugin owns for the archive pin hook
    /// ([`PluginRegistrar::register_archive_pin_owner`]). Omitted from the
    /// wire, and so from the descriptor's bytes, when the plugin owns none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_pin_owner: Option<String>,
    /// The archives this plugin pins records of, sorted
    /// ([`PluginRegistrar::register_archive_pin_participant`]). Omitted from
    /// the wire when the plugin is no participant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive_pin_targets: Vec<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl PluginDescriptor {
    /// The boundary systems that may publish knowledge: those of phases 4
    /// and 13 that hold a knowledge write grant.
    fn knowledge_writing_systems(&self) -> impl Iterator<Item = &BoundarySystemContract> {
        self.boundary_systems.iter().filter(|contract| {
            !contract.knowledge_writes.is_empty()
                && matches!(
                    contract.phase,
                    BoundaryPhase::PerceptionAndAttentionRefresh
                        | BoundaryPhase::PerspectiveAndReportMaterialization
                )
        })
    }

    /// Whether the descriptor holds a reservation it has no system to use.
    fn reserves_without_a_publisher(&self) -> bool {
        self.knowledge_publication_reservation.is_some()
            && self.knowledge_writing_systems().next().is_none()
    }
}

fn missing_descriptor_format() -> u32 {
    0
}

impl Default for PluginDescriptor {
    fn default() -> Self {
        Self {
            descriptor_format: PLUGIN_DESCRIPTOR_FORMAT_VERSION,
            name: String::new(),
            version: String::new(),
            semantic_hash: String::new(),
            event_audiences: BTreeMap::new(),
            systems: Vec::new(),
            boundary_systems: Vec::new(),
            commands: Vec::new(),
            ingress: Vec::new(),
            internal_ingress: Vec::new(),
            archive_retention_bindings: Vec::new(),
            schema_types: Vec::new(),
            record_schemas: Vec::new(),
            knowledge_schemas: Vec::new(),
            maintenance_dependency_resolvers: Vec::new(),
            owner_authorized_maintenance_participant: false,
            archive_reachability_participant: false,
            knowledge_publication_reservation: None,
            archive_pin_owner: None,
            archive_pin_targets: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PluginComponentRecord {
    pub plugin: String,
    pub state: StateKey,
    pub entity: EntityRef,
    pub component: String,
    pub value: Value,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct PluginComponentKey {
    pub(super) plugin: String,
    pub(super) state: StateKey,
    pub(super) entity: EntityRef,
    pub(super) component: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SystemDirective {
    SetComponent {
        state: StateKey,
        entity: EntityRef,
        component: String,
        value: Value,
        summary: String,
    },
    Emit {
        event_type: String,
        summary: String,
        affected: Vec<EntityRef>,
    },
    /// Runs `directive` after `after`, strictly in the future.
    ///
    /// A directive that enqueues plugin ingress, at any depth of nesting, is
    /// refused with [`ErrorCode::InvalidPayload`]: the packet it queued when
    /// it fired would carry the command or event that scheduled it as its
    /// cause but no record of when it was issued, so no load could check it
    /// against that cause. [`SystemDirective::EnqueuePluginIngress`] takes its
    /// own delay instead.
    Schedule {
        after: SimDuration,
        directive: Box<SystemDirective>,
    },
    /// Queues ingress for the issuing plugin. A zero delay is still admitted
    /// only at the next boundary cut.
    EnqueuePluginIngress {
        after: SimDuration,
        packet_type: String,
        priority: i32,
        payload: Value,
        affected: Vec<EntityRef>,
    },
}

/// Compatibility-only synchronous event reactor.
///
/// The handler runs inside the event's current transaction. Emitting another
/// event from its directives re-enters the same reactor graph and is bounded
/// by [`super::MAX_SYNCHRONOUS_REACTION_DEPTH`]. New mechanics should use a phased
/// [`BoundarySystemHandler`] instead.
pub type SimulationSystemHandler =
    fn(&SimulationView<'_>, &SimEvent) -> Result<Vec<SystemDirective>, CanwuError>;

pub type PluginCommandHandler =
    fn(&SimulationView<'_>, &CommandContext, &Value) -> Result<Vec<SystemDirective>, CanwuError>;

/// Plugin-owned callback used by the kernel maintenance coordinator. The
/// callback receives a read-scoped immutable view and must author the exact
/// proposal for its own schemas; callers never supply participant mutations.
pub type OwnerAuthorizedMaintenanceParticipant =
    fn(
        &SimulationView<'_>,
        &OwnerAuthorizedMaintenanceRequest,
        OwnerAuthorizedParticipantRole,
    ) -> Result<OwnerAuthorizedParticipantDraft, CanwuError>;

/// Namespace-aware host access used only by offline archive mark/sweep. Plugin
/// callbacks decode and authenticate their own object formats; the kernel never
/// needs to depend on downstream archive crates.
///
/// A provider a run holds is attached as
/// `Arc<dyn PluginArchiveObjectProvider + Send + Sync>`: forks share it and
/// may run on other threads, so its loads can be concurrent. The trait itself
/// does not require `Send` or `Sync`, so a borrowed provider, such as a
/// [`SimulationView`] lent to a package helper for one call, needs neither.
pub trait PluginArchiveObjectProvider {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError>;
}

impl PluginArchiveObjectProvider for () {
    fn load_plugin_archive_object(
        &self,
        _namespace: &str,
        _object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        Ok(None)
    }
}

/// Plugin-owned extension of the unified archive reachability manifest. The
/// callback is registered with the plugin descriptor, so a restored runtime
/// cannot silently omit a plugin archive from GC marking.
pub type PluginArchiveReachabilityParticipant = fn(
    &SimulationView<'_>,
    &dyn PluginArchiveObjectProvider,
    &mut ArchiveReachabilityManifest,
) -> Result<(), CanwuError>;

/// A stateless executable package whose persisted identity must change whenever
/// its authoritative behavior changes.
pub trait SimulationPlugin {
    fn name(&self) -> &str;
    /// Returns the package or rules release recorded in snapshots.
    fn version(&self) -> &str;
    /// Returns a lowercase 64-character author-controlled semantic hash.
    ///
    /// This must change when handler behavior changes even if the serialized
    /// registration descriptor remains structurally identical.
    ///
    /// A change to what a load, activation or restore accepts, which writes no
    /// state and changes no settled result, does not move a semantic hash; it
    /// is recorded in the release notes and the plugin's validation docs.
    fn semantic_hash(&self) -> &str;
    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError>;

    /// Validates plugin-owned records before the plugin becomes executable.
    ///
    /// This hook runs after record-schema validation during both initial
    /// registration and snapshot rehydration. The kernel supplies only records
    /// owned by this plugin; implementations must not mutate external state.
    /// Deleted records' tombstones are included, and their payload is JSON
    /// `null`. The kernel reaches it through the default
    /// [`Self::validate_activation_in`].
    fn validate_activation(&self, _records: &[DomainRecord]) -> Result<(), CanwuError> {
        Ok(())
    }

    /// Validates plugin-owned records before the plugin becomes executable,
    /// with what the run has committed so far. The kernel calls this, not
    /// [`Self::validate_activation`], at every activation: a run's creation
    /// from its initial scenario and the start of an exact replay (both with
    /// no committed boundary), a snapshot or checkpoint-and-journal
    /// rehydration, and a continuation restore. The default runs
    /// [`Self::validate_activation`]; a plugin whose records cite the
    /// boundary that wrote them overrides it to check that citation against
    /// `context`.
    ///
    /// A plugin that delegates to another must forward
    /// `validate_activation_in` as well (see [`KnowledgeReservedPlugin`]):
    /// a wrapper that forwards only [`Self::validate_activation`] silently
    /// drops the inner plugin's context checks.
    fn validate_activation_in(
        &self,
        records: &[DomainRecord],
        _context: &PluginActivationContext<'_>,
    ) -> Result<(), CanwuError> {
        self.validate_activation(records)
    }
}

/// What a plugin's activation check reads about the run beside its own
/// records; see [`SimulationPlugin::validate_activation_in`].
///
/// A run created from its initial scenario has committed no boundary, so a
/// record there that claims a boundary wrote it can be refused. A restored
/// run answers with its own committed count, sealed, released, and
/// continuation-restored boundaries included, and with the boundaries in its
/// retained journal. Every read is limited to the activating plugin's own
/// records and random streams, as [`SimulationPlugin::validate_activation`]
/// is limited to its own records, and reads only committed, persisted
/// evidence, so a live run and its compact restore answer alike.
pub struct PluginActivationContext<'a> {
    plugin: &'a str,
    committed_boundary_count: u64,
    history: Option<ActivationHistory<'a>>,
    /// The cancel of the restore that activates the plugin.
    cancel: Option<&'a RestoreCancel<'a>>,
}

/// The run's retained journal and its random-stream owners.
#[derive(Clone, Copy)]
struct ActivationHistory<'a> {
    evidence: &'a super::state::RuntimeEvidence,
    stream_owners: &'a BTreeMap<RandomStreamKey, (String, String)>,
}

impl std::fmt::Debug for PluginActivationContext<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginActivationContext")
            .field("plugin", &self.plugin)
            .field("committed_boundary_count", &self.committed_boundary_count)
            .field("has_retained_journal", &self.history.is_some())
            .finish()
    }
}

impl<'a> PluginActivationContext<'a> {
    pub(super) const fn new(
        plugin: &'a str,
        committed_boundary_count: u64,
        evidence: &'a super::state::RuntimeEvidence,
        stream_owners: &'a BTreeMap<RandomStreamKey, (String, String)>,
    ) -> Self {
        Self {
            plugin,
            committed_boundary_count,
            history: Some(ActivationHistory {
                evidence,
                stream_owners,
            }),
            cancel: None,
        }
    }

    /// This context for an activation that `cancel` can stop.
    pub(super) const fn watching(mut self, cancel: &'a RestoreCancel<'a>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// A context with `committed_boundary_count` and no retained journal,
    /// for a plugin's own unit tests of its activation check: every
    /// committed boundary answers as behind the cut.
    #[doc(hidden)]
    #[must_use]
    pub const fn for_tests(plugin: &'a str, committed_boundary_count: u64) -> Self {
        Self {
            plugin,
            committed_boundary_count,
            history: None,
            cancel: None,
        }
    }

    /// Fails with [`super::ErrorCode::RestoreCancelled`] once the host has
    /// asked the restore that activates this plugin to stop. A plugin whose
    /// activation check reads many records calls it every few thousand of
    /// them and returns its error, so that the restore ends soon after the
    /// request. It always succeeds outside a cancellable restore, and a
    /// plugin that never calls it only delays the end of a cancelled one.
    ///
    /// The answer depends on the host and not on the run, so a plugin must
    /// not decide anything else by it.
    pub fn check_cancelled(&self) -> Result<(), CanwuError> {
        self.cancel.map_or(Ok(()), RestoreCancel::check)
    }

    /// The activating plugin's name: the owner every read is limited to.
    #[must_use]
    pub const fn plugin(&self) -> &'a str {
        self.plugin
    }

    /// How many boundaries the run has committed: 0 on a run created from
    /// its initial scenario. Boundary IDs are dense from 1, so a boundary
    /// above this count has not happened.
    #[must_use]
    pub const fn committed_boundary_count(&self) -> u64 {
        self.committed_boundary_count
    }

    /// Whether `boundary` is in the run's retained journal: committed and
    /// after the run's last seal, release, or continuation base. Pinned
    /// boundaries are excluded. A committed boundary that is not retained
    /// lies behind that cut.
    #[must_use]
    pub fn boundary_is_retained(&self, boundary: super::BoundaryId) -> bool {
        self.retained_boundary(boundary).is_some()
    }

    /// The body of `record` at `version` if the retained boundary `boundary`
    /// wrote that version and the activating plugin owns it; `None`
    /// otherwise, including for another plugin's record.
    #[must_use]
    pub fn record_version_written_by(
        &self,
        record: &super::DomainRecordRef,
        version: u64,
        boundary: super::BoundaryId,
    ) -> Option<&'a DomainRecord> {
        self.retained_boundary(boundary)?
            .record_changes
            .iter()
            .map(|change| change.current.as_ref())
            .find(|current| {
                &current.reference == record
                    && current.version == version
                    && current.owner == self.plugin
            })
    }

    /// The random draws the retained boundary `boundary` made on the
    /// activating plugin's own streams, in the boundary's draw order; empty
    /// if the boundary is not retained.
    #[must_use]
    pub fn random_draws_of(&self, boundary: super::BoundaryId) -> Vec<&'a super::RandomDrawRecord> {
        let Some(history) = self.history else {
            return Vec::new();
        };
        let Some(record) = history.evidence.retained_boundary(boundary) else {
            return Vec::new();
        };
        record
            .random_draws
            .iter()
            .filter_map(|id| history.evidence.retained_random_draw(*id))
            .filter(|draw| {
                history
                    .stream_owners
                    .get(&draw.stream)
                    .is_some_and(|(owner, _)| owner == self.plugin)
            })
            .collect()
    }

    fn retained_boundary(&self, boundary: super::BoundaryId) -> Option<&'a super::BoundaryRecord> {
        self.history?.evidence.retained_boundary(boundary)
    }
}

/// Registers a plugin with a share of every boundary's knowledge publication
/// budget held for it, so that a host can reserve budget for a publisher it
/// does not write.
///
/// The wrapped plugin registers as it always does, then reserves the share
/// with [`PluginRegistrar::reserve_knowledge_publication`]. Its name,
/// version, semantic hash, handlers, and activation check are the plugin's
/// own; its descriptor differs only in the reservation, so a restore, an
/// exact replay, or a fork of the run registers the plugin through the same
/// wrapper, and a registration with another reservation is refused as a
/// plugin-identity mismatch.
pub struct KnowledgeReservedPlugin<'a> {
    plugin: &'a dyn SimulationPlugin,
    reservation: KnowledgePublicationReservation,
}

impl<'a> KnowledgeReservedPlugin<'a> {
    #[must_use]
    pub const fn new(
        plugin: &'a dyn SimulationPlugin,
        reservation: KnowledgePublicationReservation,
    ) -> Self {
        Self {
            plugin,
            reservation,
        }
    }
}

impl SimulationPlugin for KnowledgeReservedPlugin<'_> {
    fn name(&self) -> &str {
        self.plugin.name()
    }

    fn version(&self) -> &str {
        self.plugin.version()
    }

    fn semantic_hash(&self) -> &str {
        self.plugin.semantic_hash()
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        self.plugin.register(registrar)?;
        registrar.reserve_knowledge_publication(self.reservation)
    }

    fn validate_activation(&self, records: &[DomainRecord]) -> Result<(), CanwuError> {
        self.plugin.validate_activation(records)
    }

    fn validate_activation_in(
        &self,
        records: &[DomainRecord],
        context: &PluginActivationContext<'_>,
    ) -> Result<(), CanwuError> {
        self.plugin.validate_activation_in(records, context)
    }
}

impl PluginRegistry {
    /// The longest settled-boundary horizon any registered boundary system
    /// declares. It is read from the persisted descriptors, so a restored run
    /// keeps the same ledger as the live one.
    pub(super) fn boundary_schedule_horizon(&self) -> super::SimDuration {
        self.descriptors
            .values()
            .flat_map(|descriptor| &descriptor.boundary_systems)
            .map(|contract| contract.boundary_schedule_horizon)
            .max()
            .unwrap_or(super::SimDuration::ZERO)
    }
}

#[derive(Clone, Default)]
pub struct PluginRegistry {
    pub(super) descriptors: BTreeMap<String, PluginDescriptor>,
    pub(super) active_plugins: BTreeSet<String>,
    pub(super) systems: Vec<RegisteredSystem>,
    pub(super) boundary_systems: Vec<RegisteredBoundarySystem>,
    pub(super) commands: BTreeMap<(String, String), RegisteredCommand>,
    pub(super) ingress: BTreeMap<(String, String), PluginIngressDescriptor>,
    pub(super) internal_ingress: BTreeSet<(String, String)>,
    pub(super) archive_retention_bindings:
        BTreeMap<(String, String), PluginArchiveRetentionBinding>,
    pub(super) state_owners: BTreeMap<StateKey, String>,
    pub(super) immediate_write_states: BTreeMap<StateKey, String>,
    pub(super) boundary_writers: BTreeMap<(BoundaryWriteStage, StateKey), (String, String)>,
    pub(super) reservation_offerers: BTreeMap<StateKey, (String, String)>,
    pub(super) random_stream_owners: BTreeMap<RandomStreamKey, (String, String)>,
    pub(super) record_schemas: records::DomainRecordSchemas,
    /// Every domain-record kind some registered boundary system declares a
    /// change read of, derived from the descriptors: the kinds the run's
    /// record change index holds (gap G-129).
    pub(super) record_change_kinds: BTreeSet<canwu_core::DomainRecordKind>,
    pub(super) knowledge_schemas: knowledge::KnowledgeSchemas,
    pub(super) knowledge_kind_owners: knowledge::KnowledgeKindOwners,
    pub(super) maintenance_dependency_resolvers: BTreeMap<String, BTreeSet<String>>,
    pub(super) maintenance_participants: BTreeMap<String, OwnerAuthorizedMaintenanceParticipant>,
    pub(super) archive_reachability_participants:
        BTreeMap<String, PluginArchiveReachabilityParticipant>,
    /// Archive pin participants of active plugins: plugin name to its sorted
    /// targets and its handler.
    pub(super) archive_pin_participants: archive_pins::ArchivePinParticipants,
    /// Archive pin owners of active plugins: archive name to owner plugin.
    pub(super) archive_pin_owners: BTreeMap<String, String>,
}

#[derive(Clone)]
pub(super) struct RegisteredSystem {
    pub(super) plugin: String,
    pub(super) contract: SystemContract,
    pub(super) handler: SimulationSystemHandler,
}

#[derive(Clone)]
pub(super) struct RegisteredBoundarySystem {
    pub(super) plugin: String,
    pub(super) contract: BoundarySystemContract,
    pub(super) handler: BoundarySystemHandler,
}

#[derive(Clone)]
pub(super) struct RegisteredCommand {
    pub(super) descriptor: PluginActionDescriptor,
    pub(super) handler: PluginCommandHandler,
}

pub struct PluginRegistrar<'a> {
    pub(super) plugin: String,
    pub(super) registry: &'a mut PluginRegistry,
    pub(super) schema: &'a mut SchemaRegistry,
}

impl PluginRegistrar<'_> {
    /// Holds `reservation` of every boundary's knowledge publication budget
    /// for this plugin's systems: systems of other plugins are not shown what
    /// the plugin has not yet spent of it, and cannot take it, whatever their
    /// dispatch order (see [`KnowledgePublicationReservation`]). The
    /// reservation is part of the plugin descriptor, and so of the run's
    /// identity.
    ///
    /// Refused with [`ErrorCode::InvalidPluginRegistration`] when the
    /// reservation holds nothing, when the plugin already holds one, or when
    /// the reservations of every plugin registered so far, this one
    /// included, would together exceed the per-boundary limits of
    /// [`KnowledgeLimitsV1`].
    pub fn reserve_knowledge_publication(
        &mut self,
        reservation: KnowledgePublicationReservation,
    ) -> Result<(), CanwuError> {
        let refuse = |message: String| {
            Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                message,
            ))
        };
        if reservation.is_empty() {
            return refuse(format!(
                "plugin {} reserves no knowledge publication budget",
                self.plugin
            ));
        }
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|descriptor| descriptor.knowledge_publication_reservation.is_some())
        {
            return refuse(format!(
                "plugin {} reserved knowledge publication budget twice",
                self.plugin
            ));
        }
        let others = self
            .registry
            .descriptors
            .iter()
            .filter(|(plugin, _)| **plugin != self.plugin)
            .filter_map(|(_, descriptor)| descriptor.knowledge_publication_reservation.as_ref());
        if !knowledge_publication_reservations_fit(others.chain([&reservation])) {
            return refuse(format!(
                "the knowledge publication reservation of plugin {} and those of the plugins registered before it together exceed the per-boundary budget",
                self.plugin
            ));
        }
        let descriptor = self
            .registry
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        descriptor.name.clone_from(&self.plugin);
        descriptor.knowledge_publication_reservation = Some(reservation);
        Ok(())
    }

    pub fn register_archive_reachability_participant(
        &mut self,
        handler: PluginArchiveReachabilityParticipant,
    ) -> Result<(), CanwuError> {
        let mut candidate = self.registry.clone();
        if candidate
            .archive_reachability_participants
            .insert(self.plugin.clone(), handler)
            .is_some()
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "archive reachability participant was registered twice",
            ));
        }
        candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default()
            .archive_reachability_participant = true;
        *self.registry = candidate;
        Ok(())
    }

    /// Registers this plugin as the owner of `archive` for the archive pin
    /// hook: its own views may then collect the archive's pins
    /// ([`SimulationView::archive_pins`]). The name is part of the plugin
    /// descriptor.
    ///
    /// Refused with [`ErrorCode::InvalidPluginRegistration`] when the plugin
    /// already owns an archive, when the name is not canonical text of the
    /// form `"{plugin}/<suffix>"` with a non-empty suffix that has no `/`,
    /// or when another registered plugin owns it.
    pub fn register_archive_pin_owner(&mut self, archive: &str) -> Result<(), CanwuError> {
        let refuse = |message: String| {
            Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                message,
            ))
        };
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|descriptor| descriptor.archive_pin_owner.is_some())
        {
            return refuse(format!(
                "plugin {} registered an archive pin owner twice",
                self.plugin
            ));
        }
        if let Err(message) = archive_pins::validate_owned_archive_name(&self.plugin, archive) {
            return refuse(message);
        }
        if let Some(owner) = self.registry.archive_pin_owners.get(archive) {
            return refuse(format!(
                "archive {archive} is already owned by plugin {owner}"
            ));
        }
        self.registry
            .archive_pin_owners
            .insert(archive.to_owned(), self.plugin.clone());
        let descriptor = self
            .registry
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        descriptor.name.clone_from(&self.plugin);
        descriptor.archive_pin_owner = Some(archive.to_owned());
        Ok(())
    }

    /// Registers this plugin as a participant of the archive pin hook for
    /// `archives`: when an archive's owner collects its pins,
    /// `handler` runs with a view scoped to this plugin's own states and pins
    /// the archived records this plugin's live objects read. The sorted names
    /// are part of the plugin descriptor.
    ///
    /// A name whose owner part (everything before its last `/`) names no
    /// registered plugin is accepted and never called. Refused with
    /// [`ErrorCode::InvalidPluginRegistration`] when the plugin already
    /// registered a participant, when the list is empty or names an archive
    /// twice, when a name is not canonical text of the form
    /// `<owner plugin>/<suffix>` with a non-empty suffix, or (at the
    /// registration of the later of the two plugins) when the plugin a name's
    /// owner part names is registered but does not own it.
    pub fn register_archive_pin_participant(
        &mut self,
        archives: &[&str],
        handler: archive_pins::PluginArchivePinParticipant,
    ) -> Result<(), CanwuError> {
        let refuse = |message: String| {
            Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                message,
            ))
        };
        if self
            .registry
            .archive_pin_participants
            .contains_key(&self.plugin)
        {
            return refuse(format!(
                "plugin {} registered an archive pin participant twice",
                self.plugin
            ));
        }
        let targets = match archive_pins::validate_archive_pin_targets(archives) {
            Ok(targets) => targets,
            Err(message) => return refuse(format!("plugin {}: {message}", self.plugin)),
        };
        self.registry
            .archive_pin_participants
            .insert(self.plugin.clone(), (targets.clone(), handler));
        let descriptor = self
            .registry
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        descriptor.name.clone_from(&self.plugin);
        descriptor.archive_pin_targets = targets;
        Ok(())
    }

    pub fn register_owner_authorized_maintenance_participant(
        &mut self,
        handler: OwnerAuthorizedMaintenanceParticipant,
    ) -> Result<(), CanwuError> {
        let mut candidate = self.registry.clone();
        if candidate
            .maintenance_participants
            .insert(self.plugin.clone(), handler)
            .is_some()
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "owner-authorized maintenance participant was registered twice",
            ));
        }
        candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default()
            .owner_authorized_maintenance_participant = true;
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_maintenance_dependency_resolver(
        &mut self,
        target_namespace: impl Into<String>,
    ) -> Result<(), CanwuError> {
        let target_namespace = target_namespace.into();
        if !canonical_text(&target_namespace) || target_namespace == CORE_STATE_NAMESPACE {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "maintenance dependency target namespace is invalid",
            ));
        }
        let descriptor = MaintenanceDependencyResolverDescriptor {
            target_namespace: target_namespace.clone(),
        };
        let mut candidate = self.registry.clone();
        let plugin_descriptor = candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        if plugin_descriptor
            .maintenance_dependency_resolvers
            .contains(&descriptor)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "maintenance dependency resolver was registered twice",
            ));
        }
        plugin_descriptor
            .maintenance_dependency_resolvers
            .push(descriptor);
        plugin_descriptor.maintenance_dependency_resolvers.sort();
        candidate
            .maintenance_dependency_resolvers
            .entry(target_namespace)
            .or_default()
            .insert(self.plugin.clone());
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_record_schema(
        &mut self,
        mut schema: DomainRecordSchema,
    ) -> Result<(), CanwuError> {
        schema.canonicalize();
        schema.validate().map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!("invalid domain record schema: {error}"),
            )
        })?;
        let state = schema.state_key();
        if state.namespace == CORE_STATE_NAMESPACE {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "plugins cannot register domain record kinds in the core namespace",
            ));
        }
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|descriptor| {
                descriptor
                    .record_schemas
                    .iter()
                    .any(|candidate| candidate.kind == schema.kind)
            })
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicateDomainRecordKind,
                format!(
                    "plugin {} registered record kind {} twice",
                    self.plugin, schema.kind
                ),
            ));
        }
        if let Some((owner, existing)) = self.registry.record_schemas.get(&schema.kind) {
            if owner != &self.plugin {
                return Err(CanwuError::new(
                    ErrorCode::DuplicateDomainRecordKind,
                    format!(
                        "domain record kind {} is already owned by plugin {owner}",
                        schema.kind
                    ),
                ));
            }
            if existing != &schema {
                return Err(CanwuError::new(
                    ErrorCode::PluginManifestMismatch,
                    format!(
                        "plugin {} changed the stored schema for domain record kind {}",
                        self.plugin, schema.kind
                    ),
                ));
            }
        }
        let mut candidate = self.registry.clone();
        if candidate.immediate_write_states.contains_key(&state) {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "domain record kind {} is already exposed as immediate component state",
                    schema.kind
                ),
            ));
        }
        register_state_owners(
            &mut candidate.state_owners,
            &self.plugin,
            std::slice::from_ref(&state),
        )?;
        candidate
            .record_schemas
            .insert(schema.kind.clone(), (self.plugin.clone(), schema.clone()));
        refuse_split_watermarked_creates(&candidate.record_schemas, &candidate.descriptors)?;
        let descriptor = candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        descriptor.name.clone_from(&self.plugin);
        descriptor.record_schemas.push(schema);
        descriptor
            .record_schemas
            .sort_by(|left, right| left.kind.cmp(&right.kind));
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_knowledge_schema(
        &mut self,
        mut schema: PluginKnowledgeSchema,
    ) -> Result<(), CanwuError> {
        schema.canonicalize();
        schema.validate().map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!("invalid knowledge schema: {error}"),
            )
        })?;
        let current_count = self
            .registry
            .descriptors
            .get(&self.plugin)
            .map_or(0, |descriptor| descriptor.knowledge_schemas.len());
        if current_count >= KnowledgeLimitsV1::CURRENT.schemas_per_plugin {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "plugin knowledge schema limit exceeded",
            ));
        }
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|descriptor| {
                descriptor
                    .knowledge_schemas
                    .iter()
                    .any(|candidate| candidate.id == schema.id)
            })
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "plugin {} registered knowledge schema {:?} twice",
                    self.plugin, schema.id
                ),
            ));
        }
        if let Some(owner) = self.registry.knowledge_kind_owners.get(&schema.id.kind)
            && owner != &self.plugin
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "knowledge kind {:?} is already owned by plugin {owner}",
                    schema.id.kind
                ),
            ));
        }
        if let Some((owner, existing)) = self.registry.knowledge_schemas.get(&schema.id) {
            if owner != &self.plugin {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPluginRegistration,
                    format!(
                        "knowledge schema {:?} is already owned by plugin {owner}",
                        schema.id
                    ),
                ));
            }
            if existing != &schema {
                return Err(CanwuError::new(
                    ErrorCode::PluginManifestMismatch,
                    format!(
                        "plugin {} changed the stored knowledge schema {:?}",
                        self.plugin, schema.id
                    ),
                ));
            }
        }
        if schema.writable
            && self
                .registry
                .knowledge_schemas
                .values()
                .any(|(owner, existing)| {
                    owner == &self.plugin
                        && existing.id != schema.id
                        && existing.id.kind == schema.id.kind
                        && existing.writable
                })
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "knowledge kind {:?} already has a writable version",
                    schema.id.kind
                ),
            ));
        }
        let mut candidate = self.registry.clone();
        candidate
            .knowledge_kind_owners
            .entry(schema.id.kind.clone())
            .or_insert_with(|| self.plugin.clone());
        candidate
            .knowledge_schemas
            .insert(schema.id.clone(), (self.plugin.clone(), schema.clone()));
        let descriptor = candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        descriptor.name.clone_from(&self.plugin);
        descriptor.knowledge_schemas.push(schema);
        descriptor
            .knowledge_schemas
            .sort_by(|left, right| left.id.cmp(&right.id));
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_schema(&mut self, schema: TypeSchema) -> Result<(), CanwuError> {
        validate_type_schema(&schema)?;
        let type_name = schema.type_name.clone();
        let mut candidate_schema = self.schema.clone();
        let mut candidate_registry = self.registry.clone();
        if let Some(existing) = candidate_schema.get(&type_name) {
            if existing != &schema {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPluginRegistration,
                    format!(
                        "schema type {type_name} is already registered with a different definition"
                    ),
                ));
            }
        } else {
            candidate_schema.register(schema).map_err(|error| {
                CanwuError::new(ErrorCode::InvalidPluginRegistration, error.to_string())
            })?;
        }
        let descriptor = candidate_registry
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        if descriptor.schema_types.contains(&type_name) {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "plugin {} registered schema type {} more than once",
                    self.plugin, type_name
                ),
            ));
        }
        descriptor.name.clone_from(&self.plugin);
        descriptor.schema_types.push(type_name);
        descriptor.schema_types.sort();
        *self.schema = candidate_schema;
        *self.registry = candidate_registry;
        Ok(())
    }

    /// Declares the player-facing audience for one emitted plugin event type.
    ///
    /// This policy is persisted in the plugin descriptor and is independent
    /// from the plugin system subscription graph. Event types without a
    /// declaration remain private to player-facing projections.
    pub fn register_event_audience(
        &mut self,
        event_type: impl Into<String>,
        audience: EventAudience,
    ) -> Result<(), CanwuError> {
        let event_type = event_type.into();
        validate_event_audience_name(&event_type)?;
        validate_event_audience(&audience)?;
        let mut candidate = self.registry.clone();
        let descriptor = candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        descriptor.name.clone_from(&self.plugin);
        if descriptor
            .event_audiences
            .insert(event_type.clone(), audience)
            .is_some()
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "plugin {} already declared event audience for {event_type}",
                    self.plugin
                ),
            ));
        }
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_system(
        &mut self,
        mut contract: SystemContract,
        handler: SimulationSystemHandler,
    ) -> Result<(), CanwuError> {
        // This registration path is retained for the movement slice and
        // legacy plugins. New mechanics should register a phased boundary
        // system so their writes are staged and committed atomically.
        validate_system_contract(&self.plugin, &mut contract)?;
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|descriptor| {
                descriptor
                    .systems
                    .iter()
                    .any(|candidate| candidate.name == contract.name)
                    || descriptor
                        .boundary_systems
                        .iter()
                        .any(|candidate| candidate.name == contract.name)
            })
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicatePluginSystem,
                format!(
                    "plugin {} already registered system {}",
                    self.plugin, contract.name
                ),
            ));
        }
        let mut candidate = self.registry.clone();
        if contract
            .writes
            .iter()
            .any(|state| is_domain_record_state(&candidate.record_schemas, state))
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "domain record kinds can only be mutated by phased boundary systems",
            ));
        }
        register_state_owners(&mut candidate.state_owners, &self.plugin, &contract.writes)?;
        register_immediate_write_states(
            &mut candidate.immediate_write_states,
            &candidate.boundary_writers,
            &self.plugin,
            &contract.writes,
        )?;
        {
            let descriptor = candidate
                .descriptors
                .entry(self.plugin.clone())
                .or_default();
            descriptor.name.clone_from(&self.plugin);
            descriptor.systems.push(contract.clone());
            descriptor
                .systems
                .sort_by(|left, right| (left.phase, &left.name).cmp(&(right.phase, &right.name)));
        }
        candidate.systems.push(RegisteredSystem {
            plugin: self.plugin.clone(),
            contract,
            handler,
        });
        candidate.systems.sort_by(|left, right| {
            (left.contract.phase, &left.plugin, &left.contract.name).cmp(&(
                right.contract.phase,
                &right.plugin,
                &right.contract.name,
            ))
        });
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_boundary_system(
        &mut self,
        mut contract: BoundarySystemContract,
        handler: BoundarySystemHandler,
    ) -> Result<(), CanwuError> {
        validate_boundary_system_contract(&mut contract)?;
        validate_knowledge_write_grants(&self.plugin, &contract, &self.registry.knowledge_schemas)?;
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|descriptor| {
                descriptor
                    .systems
                    .iter()
                    .any(|candidate| candidate.name == contract.name)
                    || descriptor
                        .boundary_systems
                        .iter()
                        .any(|candidate| candidate.name == contract.name)
            })
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicatePluginSystem,
                format!(
                    "plugin {} already registered system {}",
                    self.plugin, contract.name
                ),
            ));
        }
        let plugin_writes = super::persons::plugin_owned_boundary_writes(&contract)?;
        let mut owned_state = plugin_writes.clone();
        owned_state.extend(contract.reservation_offers.iter().cloned());
        owned_state.sort();
        owned_state.dedup();
        let mut candidate = self.registry.clone();
        register_state_owners(&mut candidate.state_owners, &self.plugin, &owned_state)?;
        register_boundary_writers(
            &mut candidate.boundary_writers,
            &candidate.immediate_write_states,
            &self.plugin,
            &contract.name,
            contract.phase,
            &plugin_writes,
        )?;
        register_reservation_offerers(
            &mut candidate.reservation_offerers,
            &self.plugin,
            &contract.name,
            &contract.reservation_offers,
        )?;
        register_random_streams(
            &mut candidate.random_stream_owners,
            &self.plugin,
            &contract.name,
            &contract.random_streams,
        )?;
        {
            let descriptor = candidate
                .descriptors
                .entry(self.plugin.clone())
                .or_default();
            descriptor.name.clone_from(&self.plugin);
            descriptor.boundary_systems.push(contract.clone());
            descriptor
                .boundary_systems
                .sort_by(|left, right| (left.phase, &left.name).cmp(&(right.phase, &right.name)));
        }
        candidate
            .record_change_kinds
            .extend(contract.record_change_reads.iter().cloned());
        refuse_split_watermarked_creates(&candidate.record_schemas, &candidate.descriptors)?;
        candidate.boundary_systems.push(RegisteredBoundarySystem {
            plugin: self.plugin.clone(),
            contract,
            handler,
        });
        candidate.boundary_systems.sort_by(|left, right| {
            (left.contract.phase, &left.plugin, &left.contract.name).cmp(&(
                right.contract.phase,
                &right.plugin,
                &right.contract.name,
            ))
        });
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_command(
        &mut self,
        mut descriptor: PluginActionDescriptor,
        handler: PluginCommandHandler,
    ) -> Result<(), CanwuError> {
        validate_action_descriptor(&self.plugin, &mut descriptor)?;
        let command_key = (self.plugin.clone(), descriptor.name.clone());
        if self.registry.commands.contains_key(&command_key) {
            return Err(CanwuError::new(
                ErrorCode::DuplicatePluginCommand,
                format!(
                    "plugin {} already registered command {}",
                    self.plugin, descriptor.name
                ),
            ));
        }
        let mut candidate = self.registry.clone();
        if descriptor
            .writes
            .iter()
            .any(|state| is_domain_record_state(&candidate.record_schemas, state))
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "plugin commands cannot write domain record state directly",
            ));
        }
        register_state_owners(
            &mut candidate.state_owners,
            &self.plugin,
            &descriptor.writes,
        )?;
        register_immediate_write_states(
            &mut candidate.immediate_write_states,
            &candidate.boundary_writers,
            &self.plugin,
            &descriptor.writes,
        )?;
        {
            let plugin_descriptor = candidate
                .descriptors
                .entry(self.plugin.clone())
                .or_default();
            plugin_descriptor.name.clone_from(&self.plugin);
            plugin_descriptor.commands.push(descriptor.clone());
            plugin_descriptor
                .commands
                .sort_by(|left, right| left.name.cmp(&right.name));
        }
        candidate.commands.insert(
            command_key,
            RegisteredCommand {
                descriptor,
                handler,
            },
        );
        *self.registry = candidate;
        Ok(())
    }

    pub fn register_ingress(
        &mut self,
        descriptor: PluginIngressDescriptor,
    ) -> Result<(), CanwuError> {
        validate_ingress_descriptor(&descriptor)?;
        let key = (self.plugin.clone(), descriptor.name.clone());
        if self
            .registry
            .descriptors
            .get(&self.plugin)
            .is_some_and(|plugin| {
                plugin
                    .ingress
                    .iter()
                    .any(|candidate| candidate.name == descriptor.name)
            })
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicatePluginIngress,
                format!(
                    "plugin {} already registered ingress type {}",
                    self.plugin, descriptor.name
                ),
            ));
        }
        if self
            .registry
            .ingress
            .get(&key)
            .is_some_and(|existing| existing != &descriptor)
        {
            return Err(CanwuError::new(
                ErrorCode::PluginManifestMismatch,
                format!(
                    "plugin {} changed the stored ingress type {}",
                    self.plugin, descriptor.name
                ),
            ));
        }
        let mut candidate = self.registry.clone();
        candidate.ingress.insert(key, descriptor.clone());
        let plugin_descriptor = candidate
            .descriptors
            .entry(self.plugin.clone())
            .or_default();
        plugin_descriptor.name.clone_from(&self.plugin);
        plugin_descriptor.ingress.push(descriptor);
        plugin_descriptor
            .ingress
            .sort_by(|left, right| left.name.cmp(&right.name));
        *self.registry = candidate;
        Ok(())
    }

    /// Registers an ingress that cannot be authored through the ordinary host
    /// API and returns the opaque capability required to enqueue it.
    pub fn register_internal_ingress(
        &mut self,
        descriptor: PluginIngressDescriptor,
    ) -> Result<PluginIngressPermit, CanwuError> {
        let packet_type = descriptor.name.clone();
        self.register_ingress(descriptor)?;
        let semantic_hash = self
            .registry
            .descriptors
            .get(&self.plugin)
            .map(|descriptor| descriptor.semantic_hash.clone())
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidPluginRegistration,
                    "internal ingress owner has no plugin descriptor",
                )
            })?;
        let token = canonical_hash(
            "canwu.plugin.internal-ingress-permit.v1",
            &(&self.plugin, &packet_type, &semantic_hash),
        )?;
        self.registry
            .internal_ingress
            .insert((self.plugin.clone(), packet_type.clone()));
        let plugin_descriptor =
            self.registry
                .descriptors
                .get_mut(&self.plugin)
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidPluginRegistration,
                        "internal ingress owner descriptor disappeared",
                    )
                })?;
        plugin_descriptor.internal_ingress.push(packet_type.clone());
        plugin_descriptor.internal_ingress.sort();
        plugin_descriptor.internal_ingress.dedup();
        Ok(PluginIngressPermit {
            plugin: self.plugin.clone(),
            packet_type,
            semantic_hash,
            token,
        })
    }

    /// Registers an internal ingress whose single retained archive root must
    /// equal every declared JSON-pointer field in its payload.
    pub fn register_internal_ingress_with_archive_retention(
        &mut self,
        descriptor: PluginIngressDescriptor,
        namespace: impl Into<String>,
        object_id_json_pointers: Vec<String>,
    ) -> Result<PluginIngressPermit, CanwuError> {
        let binding = PluginArchiveRetentionBinding {
            packet_type: descriptor.name.clone(),
            namespace: namespace.into(),
            object_id_json_pointers,
        };
        validate_archive_retention_binding(&binding)?;
        let permit = self.register_internal_ingress(descriptor)?;
        let key = (self.plugin.clone(), binding.packet_type.clone());
        if self
            .registry
            .archive_retention_bindings
            .get(&key)
            .is_some_and(|existing| existing != &binding)
        {
            return Err(CanwuError::new(
                ErrorCode::PluginManifestMismatch,
                "plugin changed its stored archive-retention binding",
            ));
        }
        self.registry
            .archive_retention_bindings
            .insert(key, binding.clone());
        let plugin_descriptor =
            self.registry
                .descriptors
                .get_mut(&self.plugin)
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidPluginRegistration,
                        "archive-retention owner descriptor disappeared",
                    )
                })?;
        plugin_descriptor.archive_retention_bindings.push(binding);
        plugin_descriptor
            .archive_retention_bindings
            .sort_by(|left, right| left.packet_type.cmp(&right.packet_type));
        Ok(permit)
    }
}

impl PluginRegistry {
    pub(super) fn validate_archive_retention(
        &self,
        plugin: &str,
        packet_type: &str,
        payload: &Value,
        retention: &[PluginArchiveRetention],
    ) -> Result<(), CanwuError> {
        let Some(binding) = self
            .archive_retention_bindings
            .get(&(plugin.to_owned(), packet_type.to_owned()))
        else {
            return if retention.is_empty() {
                Ok(())
            } else {
                Err(CanwuError::new(
                    ErrorCode::InvalidPayload,
                    "plugin ingress carries undeclared archive retention",
                ))
            };
        };
        if retention.len() != 1 || retention[0].namespace != binding.namespace {
            return Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                "plugin ingress archive retention does not match its declared binding",
            ));
        }
        let object_id = &retention[0].object_id;
        if !is_canonical_hash(object_id)
            || binding.object_id_json_pointers.iter().any(|pointer| {
                payload.pointer(pointer).and_then(Value::as_str) != Some(object_id.as_str())
            })
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                "plugin ingress archive root is not bound to its authenticated payload roots",
            ));
        }
        Ok(())
    }

    pub fn register<P: SimulationPlugin + ?Sized>(
        &mut self,
        plugin: &P,
        schema: &mut SchemaRegistry,
    ) -> Result<(), CanwuError> {
        let raw_plugin_name = plugin.name();
        let plugin_name = raw_plugin_name.trim();
        if plugin_name.is_empty() || plugin_name != raw_plugin_name {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "plugin name must be non-empty and have no surrounding whitespace",
            ));
        }
        if self.active_plugins.contains(plugin_name) {
            return Err(CanwuError::new(
                ErrorCode::DuplicatePlugin,
                format!("plugin {plugin_name} is already registered"),
            ));
        }
        validate_plugin_identity(plugin_name, plugin.version(), plugin.semantic_hash())?;

        let expected_descriptor = self.descriptors.get(plugin_name).cloned();
        let mut candidate_registry = self.clone();
        let mut candidate_schema = schema.clone();
        candidate_registry.descriptors.insert(
            plugin_name.to_owned(),
            PluginDescriptor {
                descriptor_format: PLUGIN_DESCRIPTOR_FORMAT_VERSION,
                name: plugin_name.to_owned(),
                version: plugin.version().to_owned(),
                semantic_hash: plugin.semantic_hash().to_owned(),
                ..PluginDescriptor::default()
            },
        );
        let mut registrar = PluginRegistrar {
            plugin: plugin_name.to_owned(),
            registry: &mut candidate_registry,
            schema: &mut candidate_schema,
        };
        plugin.register(&mut registrar)?;
        // The archive pin name rules across plugins, checked pairwise now
        // that this plugin's own owner and participant calls are in: against
        // every plugin already registered, and this one.
        archive_pins::check_archive_pin_pairs(
            &candidate_registry.archive_pin_participants,
            &candidate_registry.archive_pin_owners,
            |name| name == plugin_name || candidate_registry.active_plugins.contains(name),
        )?;
        validate_schema_set(
            &candidate_registry.knowledge_schemas,
            &candidate_registry.knowledge_kind_owners,
        )
        .map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!("invalid knowledge schema set: {error}"),
            )
        })?;
        let Some(generated_descriptor) = candidate_registry.descriptors.get(plugin_name) else {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!("plugin {plugin_name} did not produce a descriptor"),
            ));
        };
        if generated_descriptor.reserves_without_a_publisher() {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "plugin {plugin_name} reserves knowledge publication budget but registers no knowledge-writing boundary system in phase 4 or 13"
                ),
            ));
        }
        if let Some(expected) = expected_descriptor
            && generated_descriptor != &expected
        {
            return Err(CanwuError::new(
                ErrorCode::PluginManifestMismatch,
                format!("plugin {plugin_name} registration does not match the snapshot manifest"),
            ));
        }
        candidate_registry
            .active_plugins
            .insert(plugin_name.to_owned());
        *self = candidate_registry;
        *schema = candidate_schema;
        Ok(())
    }

    pub fn descriptors(&self) -> impl Iterator<Item = &PluginDescriptor> {
        self.descriptors.values()
    }

    pub(super) fn event_audience(&self, plugin: &str, event_type: &str) -> EventAudience {
        self.descriptors
            .get(plugin)
            .and_then(|descriptor| descriptor.event_audiences.get(event_type))
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn from_descriptors(descriptors: Vec<PluginDescriptor>) -> Result<Self, CanwuError> {
        let mut registry = Self {
            descriptors: BTreeMap::new(),
            active_plugins: BTreeSet::new(),
            systems: Vec::new(),
            boundary_systems: Vec::new(),
            commands: BTreeMap::new(),
            ingress: BTreeMap::new(),
            internal_ingress: BTreeSet::new(),
            archive_retention_bindings: BTreeMap::new(),
            state_owners: BTreeMap::new(),
            immediate_write_states: BTreeMap::new(),
            boundary_writers: BTreeMap::new(),
            reservation_offerers: BTreeMap::new(),
            random_stream_owners: BTreeMap::new(),
            record_schemas: BTreeMap::new(),
            record_change_kinds: BTreeSet::new(),
            knowledge_schemas: BTreeMap::new(),
            knowledge_kind_owners: BTreeMap::new(),
            maintenance_dependency_resolvers: BTreeMap::new(),
            maintenance_participants: BTreeMap::new(),
            archive_reachability_participants: BTreeMap::new(),
            archive_pin_participants: BTreeMap::new(),
            archive_pin_owners: BTreeMap::new(),
        };
        let mut previous_plugin = None;
        for mut descriptor in descriptors {
            let plugin = descriptor.name.trim().to_owned();
            if plugin.is_empty()
                || descriptor.descriptor_format != PLUGIN_DESCRIPTOR_FORMAT_VERSION
                || descriptor.name != plugin
                || descriptor.version.trim().is_empty()
                || descriptor.version != descriptor.version.trim()
                || !is_canonical_hash(&descriptor.semantic_hash)
                || registry.descriptors.contains_key(&plugin)
                || previous_plugin
                    .as_ref()
                    .is_some_and(|previous| previous >= &plugin)
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidSnapshot,
                    "snapshot contains an invalid, unversioned, or duplicate plugin descriptor",
                ));
            }
            if descriptor
                .archive_pin_owner
                .as_ref()
                .is_some_and(|archive| {
                    archive_pins::validate_owned_archive_name(&plugin, archive).is_err()
                })
            {
                return invalid_snapshot("plugin archive pin owner name is invalid");
            }
            if !descriptor.archive_pin_targets.is_empty() {
                let targets = descriptor
                    .archive_pin_targets
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                if archive_pins::validate_archive_pin_targets(&targets).as_ref()
                    != Ok(&descriptor.archive_pin_targets)
                {
                    return invalid_snapshot(
                        "plugin archive pin targets are invalid or not in canonical order",
                    );
                }
            }
            if descriptor
                .record_schemas
                .windows(2)
                .any(|pair| pair[0].kind >= pair[1].kind)
            {
                return invalid_snapshot("plugin record schemas are not in canonical order");
            }
            for schema in &mut descriptor.record_schemas {
                let original = schema.clone();
                schema.canonicalize();
                schema.validate().map_err(|error| {
                    invalid_snapshot_error(format!("invalid domain record schema: {error}"))
                })?;
                if *schema != original {
                    return invalid_snapshot(
                        "plugin record-schema declarations are not in canonical order",
                    );
                }
                let state = schema.state_key();
                if state.namespace == CORE_STATE_NAMESPACE {
                    return invalid_snapshot(
                        "plugin record schemas cannot use the reserved core namespace",
                    );
                }
                if let Some((owner, _)) = registry.record_schemas.get(&schema.kind) {
                    return invalid_snapshot(format!(
                        "domain record kind {} is owned by both {owner} and {plugin}",
                        schema.kind
                    ));
                }
                register_state_owners(
                    &mut registry.state_owners,
                    &plugin,
                    std::slice::from_ref(&state),
                )
                .map_err(|error| {
                    invalid_snapshot_error(format!(
                        "invalid domain record state ownership descriptor: {error}"
                    ))
                })?;
                registry
                    .record_schemas
                    .insert(schema.kind.clone(), (plugin.clone(), schema.clone()));
            }
            if descriptor.knowledge_schemas.len() > KnowledgeLimitsV1::CURRENT.schemas_per_plugin
                || descriptor
                    .knowledge_schemas
                    .windows(2)
                    .any(|pair| pair[0].id >= pair[1].id)
            {
                return invalid_snapshot(
                    "plugin knowledge schemas are not in canonical order or exceed their limit",
                );
            }
            for schema in &mut descriptor.knowledge_schemas {
                let original = schema.clone();
                schema.canonicalize();
                schema.validate().map_err(|error| {
                    invalid_snapshot_error(format!("invalid knowledge schema: {error}"))
                })?;
                if *schema != original {
                    return invalid_snapshot(
                        "plugin knowledge-schema declarations are not in canonical order",
                    );
                }
                if let Some(owner) = registry.knowledge_kind_owners.get(&schema.id.kind) {
                    if owner != &plugin {
                        return invalid_snapshot(format!(
                            "knowledge kind {:?} is owned by both {owner} and {plugin}",
                            schema.id.kind
                        ));
                    }
                } else {
                    registry
                        .knowledge_kind_owners
                        .insert(schema.id.kind.clone(), plugin.clone());
                }
                if registry
                    .knowledge_schemas
                    .insert(schema.id.clone(), (plugin.clone(), schema.clone()))
                    .is_some()
                {
                    return invalid_snapshot("knowledge schema ID is duplicated");
                }
            }
            if descriptor
                .maintenance_dependency_resolvers
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
            {
                return invalid_snapshot(
                    "plugin maintenance dependency resolvers are not in canonical order",
                );
            }
            for resolver in &descriptor.maintenance_dependency_resolvers {
                if !canonical_text(&resolver.target_namespace)
                    || resolver.target_namespace == CORE_STATE_NAMESPACE
                {
                    return invalid_snapshot(
                        "plugin maintenance dependency resolver target is invalid",
                    );
                }
                registry
                    .maintenance_dependency_resolvers
                    .entry(resolver.target_namespace.clone())
                    .or_default()
                    .insert(plugin.clone());
            }
            if descriptor
                .systems
                .windows(2)
                .any(|pair| (pair[0].phase, &pair[0].name) >= (pair[1].phase, &pair[1].name))
            {
                return invalid_snapshot("plugin systems are not in canonical order");
            }
            let mut system_names = BTreeSet::new();
            for contract in &mut descriptor.systems {
                if !system_names.insert(contract.name.clone()) {
                    return invalid_snapshot("plugin descriptor has duplicate system names");
                }
                let original = contract.clone();
                validate_system_contract(&plugin, contract).map_err(|error| {
                    invalid_snapshot_error(format!("invalid plugin system descriptor: {error}"))
                })?;
                if *contract != original {
                    return invalid_snapshot(
                        "plugin system reads and writes are not in canonical order",
                    );
                }
                if contract
                    .writes
                    .iter()
                    .any(|state| is_domain_record_state(&registry.record_schemas, state))
                {
                    return invalid_snapshot(
                        "plugin systems cannot expose domain records as immediate component state",
                    );
                }
                register_state_owners(&mut registry.state_owners, &plugin, &contract.writes)
                    .map_err(|error| {
                        invalid_snapshot_error(format!(
                            "invalid plugin state ownership descriptor: {error}"
                        ))
                    })?;
                register_immediate_write_states(
                    &mut registry.immediate_write_states,
                    &registry.boundary_writers,
                    &plugin,
                    &contract.writes,
                )
                .map_err(|error| {
                    invalid_snapshot_error(format!(
                        "invalid immediate state writer descriptor: {error}"
                    ))
                })?;
            }
            if descriptor
                .boundary_systems
                .windows(2)
                .any(|pair| (pair[0].phase, &pair[0].name) >= (pair[1].phase, &pair[1].name))
            {
                return invalid_snapshot("boundary systems are not in canonical order");
            }
            for contract in &mut descriptor.boundary_systems {
                if !system_names.insert(contract.name.clone()) {
                    return invalid_snapshot("plugin descriptor has duplicate system names");
                }
                let original = contract.clone();
                validate_boundary_system_contract(contract).map_err(|error| {
                    invalid_snapshot_error(format!("invalid boundary system descriptor: {error}"))
                })?;
                validate_knowledge_write_grants(&plugin, contract, &registry.knowledge_schemas)
                    .map_err(|error| {
                        invalid_snapshot_error(format!(
                            "invalid boundary knowledge writer descriptor: {error}"
                        ))
                    })?;
                if *contract != original {
                    return invalid_snapshot(
                        "boundary system declarations are not in canonical order",
                    );
                }
                registry
                    .record_change_kinds
                    .extend(contract.record_change_reads.iter().cloned());
                let plugin_writes = super::persons::plugin_owned_boundary_writes(contract)
                    .map_err(|error| {
                        invalid_snapshot_error(format!(
                            "invalid boundary core-write descriptor: {error}"
                        ))
                    })?;
                let mut owned_state = plugin_writes.clone();
                owned_state.extend(contract.reservation_offers.iter().cloned());
                owned_state.sort();
                owned_state.dedup();
                register_state_owners(&mut registry.state_owners, &plugin, &owned_state).map_err(
                    |error| {
                        invalid_snapshot_error(format!(
                            "invalid boundary state ownership descriptor: {error}"
                        ))
                    },
                )?;
                register_boundary_writers(
                    &mut registry.boundary_writers,
                    &registry.immediate_write_states,
                    &plugin,
                    &contract.name,
                    contract.phase,
                    &plugin_writes,
                )
                .map_err(|error| {
                    invalid_snapshot_error(format!("invalid boundary writer descriptor: {error}"))
                })?;
                register_reservation_offerers(
                    &mut registry.reservation_offerers,
                    &plugin,
                    &contract.name,
                    &contract.reservation_offers,
                )
                .map_err(|error| {
                    invalid_snapshot_error(format!(
                        "invalid reservation offerer descriptor: {error}"
                    ))
                })?;
                register_random_streams(
                    &mut registry.random_stream_owners,
                    &plugin,
                    &contract.name,
                    &contract.random_streams,
                )
                .map_err(|error| {
                    invalid_snapshot_error(format!(
                        "invalid random stream ownership descriptor: {error}"
                    ))
                })?;
            }
            if descriptor
                .commands
                .windows(2)
                .any(|pair| pair[0].name >= pair[1].name)
            {
                return invalid_snapshot("plugin commands are not in canonical order");
            }
            let mut command_names = BTreeSet::new();
            for action in &mut descriptor.commands {
                if !command_names.insert(action.name.clone()) {
                    return invalid_snapshot("plugin descriptor has duplicate command names");
                }
                let original = action.clone();
                validate_action_descriptor(&plugin, action).map_err(|error| {
                    invalid_snapshot_error(format!("invalid plugin command descriptor: {error}"))
                })?;
                if *action != original {
                    return invalid_snapshot(
                        "plugin command reads and writes are not in canonical order",
                    );
                }
                if action
                    .writes
                    .iter()
                    .any(|state| is_domain_record_state(&registry.record_schemas, state))
                {
                    return invalid_snapshot(
                        "plugin commands cannot expose domain records as immediate component state",
                    );
                }
                register_state_owners(&mut registry.state_owners, &plugin, &action.writes)
                    .map_err(|error| {
                        invalid_snapshot_error(format!(
                            "invalid plugin state ownership descriptor: {error}"
                        ))
                    })?;
                register_immediate_write_states(
                    &mut registry.immediate_write_states,
                    &registry.boundary_writers,
                    &plugin,
                    &action.writes,
                )
                .map_err(|error| {
                    invalid_snapshot_error(format!(
                        "invalid immediate state writer descriptor: {error}"
                    ))
                })?;
            }
            if descriptor
                .ingress
                .windows(2)
                .any(|pair| pair[0].name >= pair[1].name)
            {
                return invalid_snapshot("plugin ingress types are not in canonical order");
            }
            for ingress in &descriptor.ingress {
                validate_ingress_descriptor(ingress).map_err(|error| {
                    invalid_snapshot_error(format!("invalid plugin ingress descriptor: {error}"))
                })?;
                if registry
                    .ingress
                    .insert((plugin.clone(), ingress.name.clone()), ingress.clone())
                    .is_some()
                {
                    return invalid_snapshot("plugin descriptor has duplicate ingress types");
                }
            }
            if descriptor
                .internal_ingress
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
                || descriptor.internal_ingress.iter().any(|name| {
                    !descriptor
                        .ingress
                        .iter()
                        .any(|ingress| &ingress.name == name)
                })
            {
                return invalid_snapshot("plugin internal ingress declarations are not canonical");
            }
            registry.internal_ingress.extend(
                descriptor
                    .internal_ingress
                    .iter()
                    .map(|name| (plugin.clone(), name.clone())),
            );
            if descriptor
                .archive_retention_bindings
                .windows(2)
                .any(|pair| pair[0].packet_type >= pair[1].packet_type)
            {
                return invalid_snapshot(
                    "plugin archive-retention bindings are not in canonical order",
                );
            }
            for binding in &descriptor.archive_retention_bindings {
                validate_archive_retention_binding(binding).map_err(|error| {
                    invalid_snapshot_error(format!(
                        "invalid plugin archive-retention binding: {error}"
                    ))
                })?;
                if !descriptor
                    .internal_ingress
                    .iter()
                    .any(|name| name == &binding.packet_type)
                    || registry
                        .archive_retention_bindings
                        .insert(
                            (plugin.clone(), binding.packet_type.clone()),
                            binding.clone(),
                        )
                        .is_some()
                {
                    return invalid_snapshot(
                        "plugin archive-retention binding lacks one internal ingress owner",
                    );
                }
            }
            for (event_type, audience) in &descriptor.event_audiences {
                validate_event_audience_name(event_type).map_err(|error| {
                    invalid_snapshot_error(format!("invalid plugin event audience: {error}"))
                })?;
                validate_event_audience(audience).map_err(|error| {
                    invalid_snapshot_error(format!("invalid plugin event audience: {error}"))
                })?;
            }
            let schema_types: BTreeSet<_> = descriptor.schema_types.iter().collect();
            if schema_types.len() != descriptor.schema_types.len()
                || descriptor
                    .schema_types
                    .windows(2)
                    .any(|pair| pair[0] >= pair[1])
                || descriptor
                    .schema_types
                    .iter()
                    .any(|name| name.trim().is_empty() || name != name.trim())
            {
                return invalid_snapshot("plugin descriptor has invalid schema type names");
            }
            previous_plugin = Some(plugin.clone());
            registry.descriptors.insert(plugin, descriptor);
        }
        validate_schema_set(&registry.knowledge_schemas, &registry.knowledge_kind_owners).map_err(
            |error| invalid_snapshot_error(format!("invalid knowledge schema set: {error}")),
        )?;
        let reservations: Vec<_> = registry
            .descriptors
            .values()
            .filter_map(|descriptor| descriptor.knowledge_publication_reservation.as_ref())
            .collect();
        if reservations
            .iter()
            .any(|reservation| reservation.is_empty())
            || !knowledge_publication_reservations_fit(reservations)
            || registry
                .descriptors
                .values()
                .any(PluginDescriptor::reserves_without_a_publisher)
        {
            return invalid_snapshot(
                "plugin knowledge publication reservations are empty, have no knowledge-writing system, or together exceed the per-boundary budget",
            );
        }
        refuse_split_watermarked_creates(&registry.record_schemas, &registry.descriptors).map_err(
            |error| {
                invalid_snapshot_error(format!("invalid watermarked create descriptor: {error}"))
            },
        )?;
        Ok(registry)
    }

    /// The reservation of every plugin with a knowledge-writing boundary
    /// system due in a boundary of `cadences` and `calendar_marks`, in which
    /// `has_admitted_events` says whether event-driven systems are due: the
    /// reservations that boundary holds.
    pub(super) fn knowledge_publication_reservations_due(
        &self,
        cadences: &[SystemCadence],
        calendar_marks: &[super::CalendarMark],
        has_admitted_events: bool,
    ) -> KnowledgePublicationReservations {
        self.descriptors
            .iter()
            .filter_map(|(plugin, descriptor)| {
                let reservation = descriptor.knowledge_publication_reservation?;
                descriptor
                    .knowledge_writing_systems()
                    .any(|contract| {
                        super::boundary_system_due(
                            contract,
                            cadences,
                            calendar_marks,
                            has_admitted_events,
                        )
                    })
                    .then(|| (plugin.clone(), reservation))
            })
            .collect()
    }

    /// The keyed-draw retirement of every random stream that declares one,
    /// read from the persisted descriptors, so a restored run retires the
    /// same draws at the same boundaries as the live one.
    pub(super) fn keyed_draw_retirements(&self) -> BTreeMap<RandomStreamKey, super::SimDuration> {
        self.descriptors
            .values()
            .flat_map(|descriptor| &descriptor.boundary_systems)
            .flat_map(|contract| &contract.keyed_draw_retirement)
            .map(|retirement| (retirement.stream.clone(), retirement.after))
            .collect()
    }

    pub(super) fn ensure_active(&self) -> Result<(), CanwuError> {
        let inactive: Vec<_> = self
            .descriptors
            .keys()
            .filter(|name| !self.active_plugins.contains(*name))
            .cloned()
            .collect();
        if inactive.is_empty() {
            return Ok(());
        }
        Err(CanwuError::new(
            ErrorCode::PluginNotActive,
            format!(
                "required plugin handlers are not active: {}",
                inactive.join(", ")
            ),
        ))
    }
}

fn validate_archive_retention_binding(
    binding: &PluginArchiveRetentionBinding,
) -> Result<(), CanwuError> {
    if binding.packet_type.trim().is_empty()
        || binding.packet_type != binding.packet_type.trim()
        || binding.namespace.is_empty()
        || binding.namespace.len() > 128
        || !binding.namespace.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'_')
        })
        || binding.object_id_json_pointers.is_empty()
        || binding
            .object_id_json_pointers
            .windows(2)
            .any(|pair| pair[0] >= pair[1])
        || binding
            .object_id_json_pointers
            .iter()
            .any(|pointer| !pointer.starts_with('/') || pointer.len() > 256 || !pointer.is_ascii())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin archive-retention binding is malformed",
        ));
    }
    Ok(())
}

/// Sorts and deduplicates a boundary system's change reads, each of which
/// needs a canonical kind and the kind's state key among the system's reads.
fn validate_record_change_reads(contract: &mut BoundarySystemContract) -> Result<(), CanwuError> {
    let kinds = contract
        .record_change_reads
        .drain(..)
        .collect::<BTreeSet<_>>();
    for kind in &kinds {
        if !super::canonical_text(&kind.namespace)
            || !super::canonical_text(&kind.name)
            || !contract.reads.contains(&records::record_state_key(kind))
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "boundary system {} declares a change read of {kind} without a canonical kind and its state-key read",
                    contract.name
                ),
            ));
        }
    }
    contract.record_change_reads.extend(kinds);
    Ok(())
}

pub(super) fn validate_state_keys(keys: &mut Vec<StateKey>) -> Result<(), CanwuError> {
    for key in keys.iter() {
        if key.namespace.trim().is_empty()
            || key.name.trim().is_empty()
            || key.namespace != key.namespace.trim()
            || key.name != key.name.trim()
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "state keys require non-empty canonical namespace and name values",
            ));
        }
    }
    let unique: BTreeSet<_> = keys.drain(..).collect();
    keys.extend(unique);
    Ok(())
}

fn validate_plugin_identity(
    name: &str,
    version: &str,
    semantic_hash: &str,
) -> Result<(), CanwuError> {
    if name.trim().is_empty()
        || name != name.trim()
        || version.trim().is_empty()
        || version != version.trim()
        || !is_canonical_hash(semantic_hash)
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugins require canonical names, versions, and 64-character semantic hashes",
        ));
    }
    Ok(())
}

fn validate_system_contract(
    _plugin: &str,
    contract: &mut SystemContract,
) -> Result<(), CanwuError> {
    if contract.name.trim().is_empty() || contract.name != contract.name.trim() {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin system name must be non-empty and have no surrounding whitespace",
        ));
    }
    if matches!(
        contract.phase,
        BoundaryPhase::EventIngress
            | BoundaryPhase::BoundarySnapshot
            | BoundaryPhase::AtomicDomainCommit
            | BoundaryPhase::ConditionalTransitionCommit
    ) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!("boundary phase {:?} is owned by the kernel", contract.phase),
        ));
    }
    if contract.cadence != SystemCadence::EventDriven {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!(
                "system {} declares {:?} cadence, but the current runtime systems are event-driven only",
                contract.name, contract.cadence
            ),
        ));
    }
    if contract.visibility != StateVisibility::SameBoundary {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!(
                "event-driven system {} must declare same-boundary visibility until the phased boundary runtime is active",
                contract.name
            ),
        ));
    }
    validate_state_keys(&mut contract.reads)?;
    validate_state_keys(&mut contract.writes)?;
    if contract.reads.contains(&StateKey::core_ingress()) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "canonical ingress can be read only by phased boundary systems",
        ));
    }
    if contract.reads.contains(&StateKey::core_boundary_schedule()) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "the boundary schedule can be read only by phased boundary systems",
        ));
    }
    Ok(())
}

fn validate_action_descriptor(
    _plugin: &str,
    descriptor: &mut PluginActionDescriptor,
) -> Result<(), CanwuError> {
    if descriptor.name.trim().is_empty() || descriptor.name != descriptor.name.trim() {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin command names must be non-empty and have no surrounding whitespace",
        ));
    }
    if let PayloadSchema::Object { properties, .. } = &descriptor.payload_schema
        && properties
            .keys()
            .any(|name| name.trim().is_empty() || name != name.trim())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin payload schema property names cannot be empty",
        ));
    }
    validate_state_keys(&mut descriptor.reads)?;
    validate_state_keys(&mut descriptor.writes)?;
    if descriptor.reads.contains(&StateKey::core_ingress()) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin commands cannot inspect the canonical ingress queue",
        ));
    }
    if descriptor
        .reads
        .contains(&StateKey::core_boundary_schedule())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin commands cannot inspect the boundary schedule",
        ));
    }
    Ok(())
}

fn validate_ingress_descriptor(descriptor: &PluginIngressDescriptor) -> Result<(), CanwuError> {
    if descriptor.name.trim().is_empty()
        || descriptor.name != descriptor.name.trim()
        || descriptor.description.trim().is_empty()
        || descriptor.description != descriptor.description.trim()
        || descriptor.class == IngressClass::Command
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin ingress types require canonical names/descriptions and cannot claim the core command class",
        ));
    }
    if let PayloadSchema::Object { properties, .. } = &descriptor.payload_schema
        && properties
            .keys()
            .any(|name| name.trim().is_empty() || name != name.trim())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin ingress payload property names cannot be empty",
        ));
    }
    Ok(())
}

fn validate_boundary_system_contract(
    contract: &mut BoundarySystemContract,
) -> Result<(), CanwuError> {
    if contract.name.trim().is_empty() || contract.name != contract.name.trim() {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "boundary system name must be non-empty and canonical",
        ));
    }
    if contract.boundary_schedule_horizon.is_negative()
        || contract.boundary_schedule_horizon > super::MAX_BOUNDARY_SCHEDULE_HORIZON
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "a boundary schedule horizon must lie between zero and the maximum horizon",
        ));
    }
    if contract.boundary_schedule_horizon != super::SimDuration::ZERO
        && !contract.reads.contains(&StateKey::core_boundary_schedule())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "a boundary schedule horizon requires the canwu.core.boundary_schedule read",
        ));
    }
    if let Some(calendar) = &contract.calendar
        && (contract.cadence == SystemCadence::EventDriven
            || !super::calendar_key_is_canonical(calendar))
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!(
                "a boundary system calendar key needs a scheduled cadence and a non-empty, trimmed label without control characters of at most {} bytes",
                super::MAX_CALENDAR_KEY_BYTES
            ),
        ));
    }
    validate_state_keys(&mut contract.reads)?;
    validate_record_change_reads(contract)?;
    validate_state_keys(&mut contract.writes)?;
    validate_state_keys(&mut contract.creates)?;
    if contract
        .creates
        .iter()
        .any(|state| !contract.writes.contains(state))
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "a boundary system can only declare creates of states it writes",
        ));
    }
    validate_state_keys(&mut contract.reservation_offers)?;
    validate_state_keys(&mut contract.reservation_requests)?;
    validate_reservation_refs(&mut contract.reservation_reads)?;
    validate_random_stream_keys(&mut contract.random_streams)?;
    contract
        .keyed_draw_retirement
        .sort_by(|left, right| left.stream.cmp(&right.stream));
    if contract
        .keyed_draw_retirement
        .windows(2)
        .any(|pair| pair[0].stream == pair[1].stream)
        || contract.keyed_draw_retirement.iter().any(|retirement| {
            retirement.after <= super::SimDuration::ZERO
                || contract
                    .random_streams
                    .binary_search(&retirement.stream)
                    .is_err()
        })
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "a keyed-draw retirement names a random stream the system declares, once, with a positive duration",
        ));
    }
    validate_canonical_names(&mut contract.emits, "boundary event type")?;
    for grant in &mut contract.knowledge_writes {
        grant.visibilities.sort();
        grant.visibilities.dedup();
        if grant.visibilities.is_empty() {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "knowledge write grants require at least one visibility",
            ));
        }
    }
    contract
        .knowledge_writes
        .sort_by(|left, right| left.schema.cmp(&right.schema));
    if contract
        .knowledge_writes
        .windows(2)
        .any(|pair| pair[0].schema >= pair[1].schema)
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "knowledge write grants must name unique schemas in canonical order",
        ));
    }
    if !contract.knowledge_writes.is_empty()
        && !matches!(
            contract.phase,
            BoundaryPhase::PerceptionAndAttentionRefresh
                | BoundaryPhase::PerspectiveAndReportMaterialization
        )
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "knowledge publication is available only in phases 4 and 13",
        ));
    }
    if contract.plugin_ingress_targets.iter().any(|target| {
        target.target_plugin.trim().is_empty()
            || target.target_plugin != target.target_plugin.trim()
            || target.packet_type.trim().is_empty()
            || target.packet_type != target.packet_type.trim()
    }) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "cross-plugin ingress targets require canonical plugin and packet names",
        ));
    }
    contract.plugin_ingress_targets.sort();
    if contract
        .plugin_ingress_targets
        .windows(2)
        .any(|pair| pair[0] >= pair[1])
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "cross-plugin ingress targets must be unique",
        ));
    }

    let may_propose_changes = matches!(
        contract.phase,
        BoundaryPhase::DomainDeltaProposal
            | BoundaryPhase::HistoricalCandidateEvaluation
            | BoundaryPhase::StrategicAggregation
            | BoundaryPhase::PerspectiveAndReportMaterialization
    );
    if (!contract.writes.is_empty()
        || !contract.emits.is_empty()
        || !contract.plugin_ingress_targets.is_empty())
        && !may_propose_changes
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!(
                "boundary system {} declares changes in kernel-owned phase {:?}",
                contract.name, contract.phase
            ),
        ));
    }
    let declares_reservations =
        !contract.reservation_offers.is_empty() || !contract.reservation_requests.is_empty();
    if declares_reservations && contract.phase != BoundaryPhase::ReservationAndAllocation {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!(
                "boundary system {} declares reservations outside reservation and allocation",
                contract.name
            ),
        ));
    }
    if !contract.reservation_reads.is_empty()
        && contract.phase <= BoundaryPhase::ReservationAndAllocation
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!(
                "boundary system {} reads allocations before reservation commit",
                contract.name
            ),
        ));
    }
    Ok(())
}

fn validate_knowledge_write_grants(
    plugin: &str,
    contract: &BoundarySystemContract,
    schemas: &super::knowledge::KnowledgeSchemas,
) -> Result<(), CanwuError> {
    for grant in &contract.knowledge_writes {
        let Some((owner, schema)) = schemas.get(&grant.schema) else {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "boundary system {plugin}.{} names an unregistered knowledge schema",
                    contract.name
                ),
            ));
        };
        if owner != plugin || !schema.writable {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "boundary system {plugin}.{} cannot write a foreign or read-only knowledge schema",
                    contract.name
                ),
            ));
        }
    }
    Ok(())
}

fn validate_reservation_refs(values: &mut Vec<ReservationRef>) -> Result<(), CanwuError> {
    if values.iter().any(|reservation| {
        reservation.plugin.trim().is_empty()
            || reservation.plugin != reservation.plugin.trim()
            || reservation.system.trim().is_empty()
            || reservation.system != reservation.system.trim()
            || reservation.request.trim().is_empty()
            || reservation.request != reservation.request.trim()
    }) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "reservation read declarations must be non-empty and canonical",
        ));
    }
    let unique: BTreeSet<_> = values.drain(..).collect();
    values.extend(unique);
    Ok(())
}

fn validate_random_stream_keys(values: &mut Vec<RandomStreamKey>) -> Result<(), CanwuError> {
    if values.iter().any(|stream| {
        stream.namespace.trim().is_empty()
            || stream.namespace != stream.namespace.trim()
            || stream.name.trim().is_empty()
            || stream.name != stream.name.trim()
            || stream.version == 0
    }) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "random stream declarations require canonical names and a nonzero version",
        ));
    }
    let unique: BTreeSet<_> = values.drain(..).collect();
    values.extend(unique);
    Ok(())
}

fn validate_canonical_names(values: &mut Vec<String>, label: &str) -> Result<(), CanwuError> {
    if values
        .iter()
        .any(|value| value.trim().is_empty() || value != value.trim())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!("{label} declarations must be non-empty and canonical"),
        ));
    }
    let unique: BTreeSet<_> = values.drain(..).collect();
    values.extend(unique);
    Ok(())
}

fn validate_event_audience_name(event_type: &str) -> Result<(), CanwuError> {
    if !canonical_text(event_type) {
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            "plugin event audience names must be non-empty and canonical",
        ));
    }
    Ok(())
}

fn validate_event_audience(audience: &EventAudience) -> Result<(), CanwuError> {
    match audience {
        EventAudience::Actor(actor) if actor.get() == 0 => {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                "plugin event audience actors must use positive actor IDs",
            ));
        }
        EventAudience::Actors(actors) => {
            if actors.is_empty() || actors.iter().any(|actor| actor.get() == 0) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPluginRegistration,
                    "plugin event audience actor lists must contain positive actor IDs",
                ));
            }
            if actors.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPluginRegistration,
                    "plugin event audience actor lists must be sorted and unique",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

fn register_state_owners(
    owners: &mut BTreeMap<StateKey, String>,
    plugin: &str,
    writes: &[StateKey],
) -> Result<(), CanwuError> {
    for key in writes {
        if key.namespace == CORE_STATE_NAMESPACE {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "plugin {plugin} cannot claim reserved state {}.{}",
                    key.namespace, key.name
                ),
            ));
        }
        if let Some(existing) = owners.get(key)
            && existing != plugin
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicateStateOwner,
                format!(
                    "state {}.{} is owned by both {existing} and {plugin}",
                    key.namespace, key.name
                ),
            ));
        }
    }
    for key in writes {
        owners.insert(key.clone(), plugin.to_owned());
    }
    Ok(())
}

fn register_boundary_writers(
    writers: &mut BTreeMap<(BoundaryWriteStage, StateKey), (String, String)>,
    immediate_writes: &BTreeMap<StateKey, String>,
    plugin: &str,
    system: &str,
    phase: BoundaryPhase,
    declared_states: &[StateKey],
) -> Result<(), CanwuError> {
    let Some(stage) = boundary_write_stage(phase) else {
        if declared_states.is_empty() {
            return Ok(());
        }
        return Err(CanwuError::new(
            ErrorCode::InvalidPluginRegistration,
            format!("boundary phase {phase:?} cannot own state writes"),
        ));
    };
    for state in declared_states {
        if let Some(immediate_plugin) = immediate_writes.get(state) {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "boundary state {}.{} conflicts with immediate writes from plugin {immediate_plugin}",
                    state.namespace, state.name
                ),
            ));
        }
        if let Some((existing_plugin, existing_system)) = writers.get(&(stage, state.clone()))
            && (existing_plugin != plugin || existing_system != system)
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicateBoundaryWriter,
                format!(
                    "boundary state {}.{} is written by both {existing_plugin}.{existing_system} and {plugin}.{system}",
                    state.namespace, state.name
                ),
            ));
        }
    }
    for state in declared_states {
        writers.insert(
            (stage, state.clone()),
            (plugin.to_owned(), system.to_owned()),
        );
    }
    Ok(())
}

/// Refuses a watermarked domain record kind
/// ([`DomainRecordIdentityReuse::Watermarked`](super::DomainRecordIdentityReuse::Watermarked))
/// whose creating systems (`BoundarySystemContract::creates`) sit in more
/// than one write stage (G-137, review R1; narrowed by CM Design's ruling of
/// 2026-12-10). A boundary commits record writes stage by stage, and the
/// kernel refuses a create below the kind's watermark; with creates in two
/// stages, ids minted in order from one counter could commit out of order
/// and fail the boundary. Two systems cannot write one state in one stage,
/// so one creating stage means one creating system, whose creates commit in
/// minting order. Updates, retirements and deletes may sit in any stage:
/// none of them mints an identity, none lowers the watermark (a dropped
/// marker is never the greatest id), and each bundle drops markers from its
/// own effects against the store it commits to.
fn refuse_split_watermarked_creates(
    record_schemas: &records::DomainRecordSchemas,
    descriptors: &BTreeMap<String, PluginDescriptor>,
) -> Result<(), CanwuError> {
    let mut first_stage: BTreeMap<&StateKey, (BoundaryWriteStage, &str, &str)> = BTreeMap::new();
    for descriptor in descriptors.values() {
        for contract in &descriptor.boundary_systems {
            let Some(stage) = boundary_write_stage(contract.phase) else {
                continue;
            };
            for state in &contract.creates {
                let kind = canwu_core::DomainRecordKind::new(&state.namespace, &state.name);
                if !records::kind_is_watermarked(record_schemas, &kind) {
                    continue;
                }
                match first_stage.get(state) {
                    Some((existing_stage, plugin, system)) if *existing_stage != stage => {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidPluginRegistration,
                            format!(
                                "watermarked domain record kind {kind} is created in two write stages: {existing_stage:?} ({plugin}.{system}) and {stage:?} ({}.{}); its creates must commit in one stage",
                                descriptor.name, contract.name
                            ),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        first_stage.insert(state, (stage, &descriptor.name, &contract.name));
                    }
                }
            }
        }
    }
    Ok(())
}

fn register_immediate_write_states(
    immediate_writes: &mut BTreeMap<StateKey, String>,
    boundary_writers: &BTreeMap<(BoundaryWriteStage, StateKey), (String, String)>,
    plugin: &str,
    writes: &[StateKey],
) -> Result<(), CanwuError> {
    for state in writes {
        if boundary_writers
            .keys()
            .any(|(_, boundary_state)| boundary_state == state)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "immediate state {}.{} conflicts with a phased boundary writer",
                    state.namespace, state.name
                ),
            ));
        }
        if immediate_writes
            .get(state)
            .is_some_and(|existing| existing != plugin)
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicateStateOwner,
                format!(
                    "immediate state {}.{} is written by multiple plugins",
                    state.namespace, state.name
                ),
            ));
        }
    }
    for state in writes {
        immediate_writes.insert(state.clone(), plugin.to_owned());
    }
    Ok(())
}

fn register_reservation_offerers(
    offerers: &mut BTreeMap<StateKey, (String, String)>,
    plugin: &str,
    system: &str,
    offered_state: &[StateKey],
) -> Result<(), CanwuError> {
    for state in offered_state {
        if let Some((existing_plugin, existing_system)) = offerers.get(state)
            && (existing_plugin != plugin || existing_system != system)
        {
            return Err(CanwuError::new(
                ErrorCode::DuplicateReservationOfferer,
                format!(
                    "reservation state {}.{} is offered by both {existing_plugin}.{existing_system} and {plugin}.{system}",
                    state.namespace, state.name
                ),
            ));
        }
    }
    for state in offered_state {
        offerers.insert(state.clone(), (plugin.to_owned(), system.to_owned()));
    }
    Ok(())
}

fn register_random_streams(
    owners: &mut BTreeMap<RandomStreamKey, (String, String)>,
    plugin: &str,
    system: &str,
    streams: &[RandomStreamKey],
) -> Result<(), CanwuError> {
    for stream in streams {
        if stream.namespace != plugin || stream.namespace == CORE_STATE_NAMESPACE {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "random stream {}.{}@{} must use its owning plugin namespace {plugin}",
                    stream.namespace, stream.name, stream.version
                ),
            ));
        }
        if let Some((existing_plugin, existing_system)) = owners.get(stream)
            && (existing_plugin != plugin || existing_system != system)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "random stream {}.{}@{} is owned by both {existing_plugin}.{existing_system} and {plugin}.{system}",
                    stream.namespace, stream.name, stream.version
                ),
            ));
        }
    }
    for stream in streams {
        owners.insert(stream.clone(), (plugin.to_owned(), system.to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{KnowledgeSubjectSchema, KnowledgeSubjectTargetKind};
    use super::*;
    use canwu_core::{CoreEntityKind, KnowledgeRecordKind, KnowledgeSchemaId};

    struct KnowledgeSchemaPlugin {
        name: &'static str,
        schemas: Vec<PluginKnowledgeSchema>,
    }

    impl SimulationPlugin for KnowledgeSchemaPlugin {
        fn name(&self) -> &str {
            self.name
        }

        fn version(&self) -> &'static str {
            "1"
        }

        fn semantic_hash(&self) -> &'static str {
            "0000000000000000000000000000000000000000000000000000000000000001"
        }

        fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
            for schema in &self.schemas {
                registrar.register_knowledge_schema(schema.clone())?;
            }
            Ok(())
        }
    }

    fn knowledge_kind() -> KnowledgeRecordKind {
        KnowledgeRecordKind::new("fixture.knowledge", "assessment")
    }

    fn knowledge_schema(version: u32, writable: bool) -> PluginKnowledgeSchema {
        PluginKnowledgeSchema {
            id: KnowledgeSchemaId::new(knowledge_kind(), version),
            schema_hash: format!("{version:064x}"),
            writable,
            payload_schema: PayloadSchema::Any,
            subjects: vec![],
            retention: crate::KnowledgeRetention::Keep,
        }
    }

    #[test]
    fn archive_retention_binding_rejects_restored_root_mismatch() {
        let root = "a".repeat(64);
        let other = "b".repeat(64);
        let binding = PluginArchiveRetentionBinding {
            packet_type: "archive_commit".to_owned(),
            namespace: "fixture.archive.directory".to_owned(),
            object_id_json_pointers: vec![
                "/commit/archive_head/membership_root".to_owned(),
                "/commit/pending_reachability/directory_root".to_owned(),
            ],
        };
        let mut registry = PluginRegistry::default();
        registry
            .archive_retention_bindings
            .insert(("fixture".to_owned(), "archive_commit".to_owned()), binding);
        let retention = vec![PluginArchiveRetention {
            namespace: "fixture.archive.directory".to_owned(),
            object_id: root.clone(),
        }];
        let payload = serde_json::json!({
            "commit": {
                "archive_head": { "membership_root": root },
                "pending_reachability": { "directory_root": other },
            }
        });
        assert_eq!(
            registry
                .validate_archive_retention("fixture", "archive_commit", &payload, &retention,)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn duplicate_schema_and_writable_conflicts_roll_back_registration() {
        let duplicate = KnowledgeSchemaPlugin {
            name: "duplicate-knowledge",
            schemas: vec![knowledge_schema(1, true), knowledge_schema(1, true)],
        };
        let mut registry = PluginRegistry::default();
        let mut types = SchemaRegistry::default();
        assert!(registry.register(&duplicate, &mut types).is_err());
        assert!(registry.descriptors.is_empty());
        assert!(registry.knowledge_schemas.is_empty());
        assert!(registry.knowledge_kind_owners.is_empty());

        let two_writable = KnowledgeSchemaPlugin {
            name: "two-writable-knowledge",
            schemas: vec![knowledge_schema(1, true), knowledge_schema(2, true)],
        };
        assert!(registry.register(&two_writable, &mut types).is_err());
        assert!(registry.descriptors.is_empty());
        assert!(registry.knowledge_schemas.is_empty());

        let first_owner = KnowledgeSchemaPlugin {
            name: "first-knowledge-owner",
            schemas: vec![knowledge_schema(1, true)],
        };
        registry
            .register(&first_owner, &mut types)
            .expect("the first kind owner should register");
        let before = registry.clone();
        let second_owner = KnowledgeSchemaPlugin {
            name: "second-knowledge-owner",
            schemas: vec![knowledge_schema(2, true)],
        };
        assert!(registry.register(&second_owner, &mut types).is_err());
        assert_eq!(registry.descriptors, before.descriptors);
        assert_eq!(registry.knowledge_schemas, before.knowledge_schemas);
        assert_eq!(registry.knowledge_kind_owners, before.knowledge_kind_owners);
    }

    #[test]
    fn schema_hash_mismatch_blocks_exact_rehydration() {
        let plugin = KnowledgeSchemaPlugin {
            name: "rehydrated-knowledge",
            schemas: vec![knowledge_schema(1, true)],
        };
        let mut registry = PluginRegistry::default();
        let mut types = SchemaRegistry::default();
        registry
            .register(&plugin, &mut types)
            .expect("fixture plugin should register");
        let mut descriptors = registry.descriptors().cloned().collect::<Vec<_>>();
        descriptors[0].knowledge_schemas[0].schema_hash =
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".to_owned();
        let mut rehydrated = PluginRegistry::from_descriptors(descriptors)
            .expect("the altered descriptor remains structurally valid");
        let error = rehydrated
            .register(&plugin, &mut SchemaRegistry::default())
            .expect_err("exact rehydration must compare the persisted schema hash");
        assert_eq!(error.code, ErrorCode::PluginManifestMismatch);
    }

    #[test]
    fn schema_limit_accepts_boundary_and_rejects_plus_one_atomically() {
        let boundary = KnowledgeSchemaPlugin {
            name: "knowledge-limit-boundary",
            schemas: (1..=KnowledgeLimitsV1::CURRENT.schemas_per_plugin)
                .map(|version| {
                    knowledge_schema(
                        u32::try_from(version).expect("schema limit fits u32"),
                        version == 1,
                    )
                })
                .collect(),
        };
        let mut registry = PluginRegistry::default();
        registry
            .register(&boundary, &mut SchemaRegistry::default())
            .expect("the exact schema limit should be admitted");
        assert_eq!(
            registry.knowledge_schemas.len(),
            KnowledgeLimitsV1::CURRENT.schemas_per_plugin
        );

        let overflow = KnowledgeSchemaPlugin {
            name: "knowledge-limit-overflow",
            schemas: (1..=KnowledgeLimitsV1::CURRENT.schemas_per_plugin + 1)
                .map(|version| {
                    knowledge_schema(
                        u32::try_from(version).expect("schema limit fits u32"),
                        version == 1,
                    )
                })
                .collect(),
        };
        let mut rejected = PluginRegistry::default();
        let error = rejected
            .register(&overflow, &mut SchemaRegistry::default())
            .expect_err("schema limit plus one must reject the whole plugin");
        assert_eq!(error.code, ErrorCode::InvalidPluginRegistration);
        assert!(rejected.descriptors.is_empty());
        assert!(rejected.knowledge_schemas.is_empty());
    }

    #[test]
    fn knowledge_schema_registration_canonicalizes_roles_and_targets() {
        let mut schema = knowledge_schema(1, true);
        schema.subjects = vec![
            KnowledgeSubjectSchema {
                role: "zeta".to_owned(),
                targets: vec![
                    KnowledgeSubjectTargetKind::AnyEntity,
                    KnowledgeSubjectTargetKind::Core(CoreEntityKind::Person),
                    KnowledgeSubjectTargetKind::AnyEntity,
                ],
                required: false,
                multiple: true,
            },
            KnowledgeSubjectSchema {
                role: "alpha".to_owned(),
                targets: vec![KnowledgeSubjectTargetKind::Event],
                required: true,
                multiple: false,
            },
        ];
        let plugin = KnowledgeSchemaPlugin {
            name: "canonical-knowledge",
            schemas: vec![schema],
        };
        let mut registry = PluginRegistry::default();
        registry
            .register(&plugin, &mut SchemaRegistry::default())
            .expect("registrar should canonicalize declarations transactionally");
        let stored = &registry
            .descriptors
            .get(plugin.name)
            .expect("descriptor exists")
            .knowledge_schemas[0];
        assert_eq!(stored.subjects[0].role, "alpha");
        assert_eq!(stored.subjects[1].role, "zeta");
        assert_eq!(stored.subjects[1].targets.len(), 2);
        assert!(stored.validate().is_ok());
    }

    #[test]
    fn invalid_schema_version_and_hash_roll_back_registration() {
        let mut version_zero = knowledge_schema(0, true);
        version_zero.schema_hash =
            "0000000000000000000000000000000000000000000000000000000000000000".to_owned();
        let invalid_version = KnowledgeSchemaPlugin {
            name: "invalid-knowledge-version",
            schemas: vec![version_zero],
        };
        let mut registry = PluginRegistry::default();
        let mut types = SchemaRegistry::default();
        assert!(registry.register(&invalid_version, &mut types).is_err());
        assert!(registry.descriptors.is_empty());
        assert!(registry.knowledge_schemas.is_empty());

        let mut bad_hash = knowledge_schema(1, true);
        bad_hash.schema_hash = "not-a-canonical-hash".to_owned();
        let invalid_hash = KnowledgeSchemaPlugin {
            name: "invalid-knowledge-hash",
            schemas: vec![bad_hash],
        };
        assert!(registry.register(&invalid_hash, &mut types).is_err());
        assert!(registry.descriptors.is_empty());
        assert!(registry.knowledge_schemas.is_empty());
    }

    #[test]
    fn knowledge_write_grants_reject_invalid_phase_and_foreign_owner() {
        #[allow(clippy::unnecessary_wraps)]
        fn no_op_boundary(
            _view: &crate::SimulationView<'_>,
            _context: &crate::BoundaryContext,
        ) -> Result<crate::BoundaryProposal, CanwuError> {
            Ok(crate::BoundaryProposal::default())
        }

        let owner = KnowledgeSchemaPlugin {
            name: "knowledge-grant-owner",
            schemas: vec![knowledge_schema(1, true)],
        };
        let foreign = KnowledgeSchemaPlugin {
            name: "knowledge-grant-foreign",
            schemas: vec![PluginKnowledgeSchema {
                id: KnowledgeSchemaId::new(
                    KnowledgeRecordKind::new("fixture.foreign", "assessment"),
                    1,
                ),
                schema_hash: "f000000000000000000000000000000000000000000000000000000000000000"
                    .to_owned(),
                writable: true,
                payload_schema: PayloadSchema::Any,
                subjects: Vec::new(),
                retention: crate::KnowledgeRetention::Keep,
            }],
        };
        let mut registry = PluginRegistry::default();
        let mut types = SchemaRegistry::default();
        registry
            .register(&owner, &mut types)
            .expect("knowledge owner should register");
        registry
            .register(&foreign, &mut types)
            .expect("foreign fixture should register");
        let before = registry.clone();

        let mut phase7 = BoundarySystemContract::new(
            "invalid-phase7-publication",
            crate::BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        phase7.knowledge_writes = vec![crate::KnowledgeWriteGrant {
            schema: knowledge_schema(1, true).id,
            visibilities: vec![StateVisibility::SameBoundary],
        }];
        let mut owner_registry = registry.clone();
        let mut owner_types = types.clone();
        let mut registrar = PluginRegistrar {
            plugin: owner.name.to_owned(),
            registry: &mut owner_registry,
            schema: &mut owner_types,
        };
        let error = registrar
            .register_boundary_system(phase7, no_op_boundary)
            .expect_err("phase 7 must reject knowledge publication grants");
        assert_eq!(error.code, ErrorCode::InvalidPluginRegistration);
        assert_eq!(owner_registry.descriptors, before.descriptors);

        let mut foreign_grant = BoundarySystemContract::new(
            "foreign-knowledge-grant",
            crate::BoundaryPhase::PerspectiveAndReportMaterialization,
            SystemCadence::Daily,
        );
        foreign_grant.knowledge_writes = vec![crate::KnowledgeWriteGrant {
            schema: knowledge_schema(1, true).id,
            visibilities: vec![StateVisibility::SameBoundary],
        }];
        let mut foreign_registry = registry;
        let mut registrar = PluginRegistrar {
            plugin: foreign.name.to_owned(),
            registry: &mut foreign_registry,
            schema: &mut types,
        };
        let error = registrar
            .register_boundary_system(foreign_grant, no_op_boundary)
            .expect_err("a plugin cannot claim another plugin's writable schema");
        assert_eq!(error.code, ErrorCode::InvalidPluginRegistration);
        assert_eq!(foreign_registry.descriptors, before.descriptors);
    }
}
