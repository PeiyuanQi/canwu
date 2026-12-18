// Shared fixture of the resource archive horizon tests (G-140, §11).
// `src/horizon_tests.rs` includes this file with `include!`, so it holds no
// inner attribute or inner doc comment.
//
// A content-addressed store that counts what the runtime and the host load,
// a test plugin that holds archived records (its pins, a holding admitted
// through `resource_archive_pin_admissible_in_view` in phase 7, and a
// handler that can fail at apply), and a driver for ordinary commits and
// horizon steps on either runtime handle. Every collection is ordered, so a
// run is a function of its inputs.

use canwu_api::{
    ArchiveObjectCacheHandle, ArchivePinSet, ArchivePins, ArchiveReachabilityManifest,
    ArchiveSweepFloorV1, ArchiveSweepHandle, BoundaryContext, BoundaryDirective, BoundaryPhase,
    BoundaryProposal, BoundaryReceipt, BoundaryRequest, BoundarySystemContract, Canwu, CanwuError,
    CanwuRun, Command, CommandAttemptOutcome, CommandAttemptRecord, CommandContext,
    CommandEnvelope, CommandRequest, CommandRequestId, CompactedCanwu, DomainRecord,
    DomainRecordClass, DomainRecordKind, DomainRecordLifecycle, DomainRecordRef,
    DomainRecordSchema, DomainRecordType, DomainRecordVersionRef, DomainRecordVersionSource,
    DomainValueKindClass, EntityRef, ErrorCode, IngressReceipt, Issuer, KnowledgeHolderRef,
    PayloadSchema, PersonId, PluginActionDescriptor, PluginArchiveObjectProvider, PluginRegistrar,
    Scenario, SimDuration, SimEvent, SimTime, SimulationPlugin, SimulationView, StateKey,
    StatePageRetentionLedger, SystemCadence, SystemDirective, archive_sweep_keep_set,
};
use canwu_resource::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock, RwLock};

// ---------------------------------------------------------------------------
// The store
// ---------------------------------------------------------------------------

/// Every namespace of the resource archive, the filter included.
pub const RESOURCE_NAMESPACES: [&str; 6] = [
    RESOURCE_ARCHIVE_BLOB_NAMESPACE,
    RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
    RESOURCE_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
    RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
    RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
    RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
];

/// Bytes counted for every stored object beside its own bytes (§12).
pub const OBJECT_OVERHEAD_BYTES: u64 = 64;

type Objects = BTreeMap<(String, String), Vec<u8>>;
type Loads = BTreeMap<(String, String), u64>;

thread_local! {
    /// Filter pages the runtime loaded through the provider on this thread.
    static THREAD_FILTER_LOADS: Cell<u64> = const { Cell::new(0) };
}

/// Filter-page loads the runtime made through the provider on the calling
/// thread since the last call, which resets the count.
pub fn take_thread_filter_loads() -> u64 {
    THREAD_FILTER_LOADS.with(|loads| loads.replace(0))
}

/// A content-addressed archive store shared by the host and the runtime. It
/// counts every load the runtime makes through the provider and every load
/// the host makes through the resource store, by namespace and object id.
#[derive(Clone, Default)]
pub struct Store {
    objects: Arc<RwLock<Objects>>,
    retention: Arc<RwLock<BTreeMap<String, ResourceArchiveRetentionHandleV1>>>,
    provider_loads: Arc<RwLock<Loads>>,
    host_loads: Arc<RwLock<Loads>>,
    /// The store floor (G-138): raised before a sweep deletes anything.
    floor: Arc<RwLock<ArchiveSweepFloorV1>>,
}

impl Store {
    /// A copy that shares nothing with this store.
    pub fn deep_copy(&self) -> Self {
        Self {
            objects: Arc::new(RwLock::new(self.objects.read().unwrap().clone())),
            retention: Arc::new(RwLock::new(self.retention.read().unwrap().clone())),
            provider_loads: Arc::default(),
            host_loads: Arc::default(),
            floor: Arc::new(RwLock::new(self.floor.read().unwrap().clone())),
        }
    }

    pub fn get(&self, namespace: &str, id: &str) -> Option<Vec<u8>> {
        self.objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), id.to_owned()))
            .cloned()
    }

    /// Replaces an object, `None` removing it; returns what was there.
    pub fn swap(&self, namespace: &str, id: &str, bytes: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let mut objects = self.objects.write().unwrap();
        let key = (namespace.to_owned(), id.to_owned());
        match bytes {
            Some(bytes) => objects.insert(key, bytes),
            None => objects.remove(&key),
        }
    }

    /// The ids stored in `namespace`, in order.
    pub fn ids(&self, namespace: &str) -> BTreeSet<String> {
        self.objects
            .read()
            .unwrap()
            .keys()
            .filter(|(stored, _)| stored == namespace)
            .map(|(_, id)| id.clone())
            .collect()
    }

    /// Every object of the resource archive namespaces, by namespace.
    pub fn resource_objects(&self) -> BTreeMap<String, BTreeMap<String, Vec<u8>>> {
        let mut by_namespace: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
        for ((namespace, id), bytes) in self.objects.read().unwrap().iter() {
            if RESOURCE_NAMESPACES.contains(&namespace.as_str()) {
                by_namespace
                    .entry(namespace.clone())
                    .or_default()
                    .insert(id.clone(), bytes.clone());
            }
        }
        by_namespace
    }

    /// Stored bytes and objects of `namespaces`.
    pub fn footprint(&self, namespaces: &[&str]) -> (u64, u64) {
        let objects = self.objects.read().unwrap();
        let mut bytes = 0;
        let mut count = 0;
        for ((namespace, _), stored) in objects.iter() {
            if namespaces.contains(&namespace.as_str()) {
                bytes += stored.len() as u64;
                count += 1;
            }
        }
        (bytes, count)
    }

    /// The counted size of `namespaces`: stored bytes plus 64 B an object.
    pub fn counted_bytes(&self, namespaces: &[&str]) -> u64 {
        let (bytes, objects) = self.footprint(namespaces);
        bytes + objects * OBJECT_OVERHEAD_BYTES
    }

    /// Provider loads since the last call, by namespace and id; resets them.
    pub fn take_provider_loads(&self) -> Loads {
        std::mem::take(&mut *self.provider_loads.write().unwrap())
    }

    /// Host loads since the last call, by namespace and id; resets them.
    pub fn take_host_loads(&self) -> Loads {
        std::mem::take(&mut *self.host_loads.write().unwrap())
    }

    /// The loads of `namespace` in `loads`.
    pub fn in_namespace(loads: &Loads, namespace: &str) -> u64 {
        loads
            .iter()
            .filter(|((stored, _), _)| stored == namespace)
            .map(|(_, count)| *count)
            .sum()
    }

    /// Every retention handle the store holds, as a sweep sees it.
    pub fn sweep_handles(&self) -> Vec<ArchiveSweepHandle> {
        self.retention
            .read()
            .unwrap()
            .values()
            .map(ArchiveSweepHandle::from)
            .collect()
    }

    pub fn retention_handles(&self) -> BTreeMap<String, ResourceArchiveRetentionHandleV1> {
        self.retention.read().unwrap().clone()
    }

    /// The store floor beside the saves.
    pub fn floor(&self) -> ArchiveSweepFloorV1 {
        self.floor.read().unwrap().clone()
    }

    /// The host's sweep (G-138, §7): merges `sweep_floor` into the store
    /// floor, then deletes, in the resource archive namespaces only, every
    /// object `keep` does not name. Returns the deleted ids by namespace.
    pub fn sweep(
        &self,
        manifest: &ArchiveReachabilityManifest,
        sweep_floor: &ArchiveSweepFloorV1,
    ) -> BTreeMap<String, BTreeSet<String>> {
        let keep = archive_sweep_keep_set(manifest, &self.sweep_handles())
            .expect("no handle is stored but unqueued");
        self.floor.write().unwrap().merge(sweep_floor);
        let mut deleted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut objects = self.objects.write().unwrap();
        objects.retain(|(namespace, id), _| {
            if !RESOURCE_NAMESPACES.contains(&namespace.as_str()) {
                return true;
            }
            let kept = keep.get(namespace).is_some_and(|ids| ids.contains(id));
            if !kept {
                deleted
                    .entry(namespace.clone())
                    .or_default()
                    .insert(id.clone());
            }
            kept
        });
        deleted
    }
}

impl ResourceArchiveStore for Store {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), ResourceError> {
        self.objects
            .write()
            .unwrap()
            .insert((namespace.to_owned(), object_id.to_owned()), bytes.to_vec());
        Ok(())
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        *self
            .host_loads
            .write()
            .unwrap()
            .entry((namespace.to_owned(), object_id.to_owned()))
            .or_default() += 1;
        Ok(self.get(namespace, object_id))
    }

    fn persist_resource_archive_retention(
        &self,
        handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        self.retention
            .write()
            .unwrap()
            .insert(handle.id.clone(), handle.clone());
        Ok(())
    }

    fn finalize_resource_archive_retention(
        &self,
        handle_id: &str,
        phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        self.retention
            .write()
            .unwrap()
            .get_mut(handle_id)
            .ok_or_else(|| ResourceError::NotFound("retention handle unavailable".to_owned()))?
            .phase = phase;
        Ok(())
    }
}

impl PluginArchiveObjectProvider for Store {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        *self
            .provider_loads
            .write()
            .unwrap()
            .entry((namespace.to_owned(), object_id.to_owned()))
            .or_default() += 1;
        if namespace == RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE {
            THREAD_FILTER_LOADS.with(|loads| loads.set(loads.get() + 1));
        }
        Ok(self.get(namespace, object_id))
    }
}

// ---------------------------------------------------------------------------
// The holder plugin
// ---------------------------------------------------------------------------

pub const HOLDER_PLUGIN_NAME: &str = "fixture-holder";
pub const HOLDER_COMMAND: &str = "set";
pub const HOLDING_ADMITTED_EVENT: &str = "fixture.holder.holding_admitted.v1";
pub const HOLDING_REFUSED_EVENT: &str = "fixture.holder.holding_refused.v1";
const COMPONENT: &str = "value";

/// What the host sets through the holder's command: the pins its live
/// objects hold, whether its pin handler fails, and a holding to admit.
pub fn control_key() -> StateKey {
    StateKey::new("fixture.holder", "control")
}

/// What the holder's phase-7 system admitted.
pub fn holdings_key() -> StateKey {
    StateKey::new("fixture.holder", "holdings")
}

/// The person whose components hold the holder's state.
pub fn holder_entity() -> EntityRef {
    EntityRef::Person(PersonId::new(CUSTODIAN))
}

/// A test plugin whose live objects read archived resource records.
pub struct HolderPlugin;

impl SimulationPlugin for HolderPlugin {
    fn name(&self) -> &'static str {
        HOLDER_PLUGIN_NAME
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000140f0"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        registrar.register_command(
            PluginActionDescriptor {
                name: HOLDER_COMMAND.to_owned(),
                description: "Sets the holder's pins, its handler failure, and a holding request"
                    .to_owned(),
                payload_schema: PayloadSchema::Any,
                reads: vec![control_key()],
                writes: vec![control_key()],
            },
            set_control,
        )?;
        registrar.register_archive_pin_participant(&[RESOURCE_ARCHIVE_PIN_ARCHIVE], pin_held)?;
        let mut hold = BoundarySystemContract::new(
            "hold",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        hold.reads = vec![
            control_key(),
            holdings_key(),
            DomainRecordSchema::for_record::<ResourceRuntimeRecord>().state_key(),
            resource_hot_terminal_state_key(),
        ];
        hold.writes = vec![holdings_key()];
        hold.emits = vec![
            HOLDING_ADMITTED_EVENT.to_owned(),
            HOLDING_REFUSED_EVENT.to_owned(),
        ];
        registrar.register_boundary_system(hold, hold_requested)
    }
}

// The command handler's signature is the runtime's, so it returns `Result`.
#[allow(clippy::unnecessary_wraps)]
fn set_control(
    _view: &SimulationView<'_>,
    _context: &CommandContext,
    payload: &Value,
) -> Result<Vec<SystemDirective>, CanwuError> {
    Ok(vec![SystemDirective::SetComponent {
        state: control_key(),
        entity: holder_entity(),
        component: COMPONENT.to_owned(),
        value: payload.clone(),
        summary: "The holder's control changed".to_owned(),
    }])
}

fn pin_pairs(value: &Value) -> Vec<(String, String)> {
    value
        .get("pins")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pair| {
            Some((
                pair.get(0)?.as_str()?.to_owned(),
                pair.get(1)?.as_str()?.to_owned(),
            ))
        })
        .collect()
}

/// The holder's pin handler: what its control and its admitted holdings
/// hold. It fails while the control says so, which only a command changes.
fn pin_held(view: &SimulationView<'_>, pins: &mut ArchivePins<'_>) -> Result<(), CanwuError> {
    let person = holder_entity();
    if let Some(control) = view.component(&control_key(), &person, COMPONENT)? {
        if control.get("fail") == Some(&Value::Bool(true)) {
            return Err(CanwuError::new(
                ErrorCode::InvalidPayload,
                "the holder's records are unavailable",
            ));
        }
        for (key, holder) in pin_pairs(control) {
            pins.pin(&key, &holder)?;
        }
    }
    if let Some(holdings) = view.component(&holdings_key(), &person, COMPONENT)? {
        for (key, holder) in pin_pairs(holdings) {
            pins.pin(&key, &holder)?;
        }
    }
    Ok(())
}

/// The holder's phase-7 system: admits the control's holding request once,
/// in a boundary at or after its due time, when every key it names is
/// admissible (`resource_archive_pin_admissible_in_view`); a refusal is
/// recorded as the holding's refusal event.
fn hold_requested(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let person = holder_entity();
    let Some(control) = view.component(&control_key(), &person, COMPONENT)?.cloned() else {
        return Ok(BoundaryProposal::default());
    };
    let Some(request) = control.get("request").filter(|value| !value.is_null()) else {
        return Ok(BoundaryProposal::default());
    };
    let id = request["id"].as_str().unwrap_or_default().to_owned();
    let due = SimTime::from_minutes(request["due"].as_i64().unwrap_or_default());
    if context.at < due {
        return Ok(BoundaryProposal::default());
    }
    let mut holdings = view
        .component(&holdings_key(), &person, COMPONENT)?
        .cloned()
        .unwrap_or_else(|| json!({ "pins": [], "done": [] }));
    if holdings["done"]
        .as_array()
        .is_some_and(|done| done.iter().any(|value| value.as_str() == Some(id.as_str())))
    {
        return Ok(BoundaryProposal::default());
    }
    let keys: Vec<ResourceTerminalRecordKeyV1> = serde_json::from_value(request["keys"].clone())
        .map_err(|error| CanwuError::new(ErrorCode::InvalidPayload, error.to_string()))?;
    let holder = request["holder"].as_str().unwrap_or("holding").to_owned();
    let mut admitted = true;
    for key in &keys {
        if !resource_archive_pin_admissible_in_view(view, key)? {
            admitted = false;
        }
    }
    holdings["done"]
        .as_array_mut()
        .expect("done is a list")
        .push(json!(id));
    if admitted {
        let held = holdings["pins"].as_array_mut().expect("pins is a list");
        for key in &keys {
            let pin = resource_archive_pin_key(key)
                .map_err(|error| CanwuError::new(ErrorCode::InvalidPayload, error.to_string()))?;
            held.push(json!([pin, holder]));
        }
    }
    Ok(BoundaryProposal {
        directives: vec![
            BoundaryDirective::SetComponent {
                state: holdings_key(),
                entity: person.clone(),
                component: COMPONENT.to_owned(),
                value: holdings,
                summary: "The holder settled a holding".to_owned(),
            },
            BoundaryDirective::Emit {
                event_type: if admitted {
                    HOLDING_ADMITTED_EVENT
                } else {
                    HOLDING_REFUSED_EVENT
                }
                .to_owned(),
                summary: format!("holding {id}"),
                affected: vec![person],
            },
        ],
        ..BoundaryProposal::default()
    })
}

/// The holding events of the holder in `events`: `(id, admitted)`.
pub fn holding_events(events: &[SimEvent]) -> Vec<(String, bool)> {
    events
        .iter()
        .filter_map(|event| {
            let (plugin, event_type) = event.kind.plugin_identity()?;
            if plugin != HOLDER_PLUGIN_NAME {
                return None;
            }
            let id = event.summary.strip_prefix("holding ")?.to_owned();
            Some((id, event_type == HOLDING_ADMITTED_EVENT))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Plugins, world, run
// ---------------------------------------------------------------------------

pub const NAMESPACE: &str = "fixture.resource";
/// The custodian of both accounts; the holder plugin's person.
pub const CUSTODIAN: u64 = 1;
/// A second lease holder.
pub const SECOND: u64 = 2;
/// A requester that owns no demand: its allocation passes settle as
/// recorded rejections, one `Outcome` each.
pub const OUTSIDER: u64 = 3;

pub fn holder(value: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(value))
}

pub fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}

pub fn outcome_key(value: &str) -> ResourceTerminalRecordKeyV1 {
    ResourceTerminalRecordKeyV1::Outcome(key(value))
}

pub fn pin_of(record: &ResourceTerminalRecordKeyV1) -> String {
    resource_archive_pin_key(record).expect("pin key")
}

pub fn account(name: &str) -> ResourceAccountId {
    ResourceAccountId::new(format!("fixture:account:{name}")).expect("account")
}

pub fn minutes(value: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::minutes(value)
}

pub fn days(value: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::days(value)
}

pub fn resource_plugin() -> &'static ResourcePlugin {
    static PLUGIN: OnceLock<ResourcePlugin> = OnceLock::new();
    PLUGIN.get_or_init(ResourcePlugin::default)
}

pub static HOLDER: HolderPlugin = HolderPlugin;

pub fn plugins() -> [&'static dyn SimulationPlugin; 2] {
    [resource_plugin(), &HOLDER]
}

/// The namespace of the provider's evidence records, which a lease locks
/// and a loss or an inflow credit cites, in [`evidence_run`]s.
pub const EVIDENCE_NAMESPACE: &str = "fixture.provider";
/// The plugin that owns the evidence records.
pub const PROVIDER: &str = "fixture-provider";

/// The evidence record `id`, at its first version.
pub fn evidence(id: &str) -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new(EVIDENCE_NAMESPACE, "evidence", id),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}

/// The scenario record behind [`evidence`].
pub fn evidence_record(version: &DomainRecordVersionRef) -> DomainRecord {
    DomainRecord {
        reference: version.record.clone(),
        owner: PROVIDER.to_owned(),
        class: DomainRecordClass::Record,
        version: version.version,
        lifecycle: DomainRecordLifecycle::Active,
        payload: json!({ "evidence": version.record.id }),
        references: Vec::new(),
    }
}

struct EvidenceRecord;

impl DomainRecordType for EvidenceRecord {
    type Payload = Value;
    type Class = DomainValueKindClass;
    const NAMESPACE: &'static str = EVIDENCE_NAMESPACE;
    const NAME: &'static str = "evidence";
}

/// Owns the evidence records and does nothing else.
pub struct ProviderPlugin;

impl SimulationPlugin for ProviderPlugin {
    fn name(&self) -> &'static str {
        PROVIDER
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000140e0"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::for_record::<EvidenceRecord>();
        schema.payload_schema = PayloadSchema::Any;
        registrar.register_record_schema(schema)
    }
}

pub static PROVIDER_PLUGIN: ProviderPlugin = ProviderPlugin;

/// The resource plugin that reads the evidence records.
pub fn evidence_resource_plugin() -> &'static ResourcePlugin {
    static PLUGIN: OnceLock<ResourcePlugin> = OnceLock::new();
    PLUGIN.get_or_init(|| {
        ResourcePlugin::new([DomainRecordKind::new(EVIDENCE_NAMESPACE, "evidence")])
    })
}

/// The plugins of an [`evidence_run`].
pub fn evidence_plugins() -> [&'static dyn SimulationPlugin; 3] {
    [evidence_resource_plugin(), &HOLDER, &PROVIDER_PLUGIN]
}

/// A compacted run of `resource` with the evidence records `ids`, the
/// provider and the holder, and `store` attached.
pub fn evidence_run(
    seed: u64,
    resource: ResourceState,
    store: &Store,
    ids: &[&str],
) -> CompactedCanwu {
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(CUSTODIAN)),
            EntityRef::Person(PersonId::new(SECOND)),
            EntityRef::Person(PersonId::new(OUTSIDER)),
        ],
    )
    .with_domain_records(
        ids.iter()
            .map(|id| evidence_record(&evidence(id)))
            .chain(resource.into_records().expect("resource records"))
            .collect(),
    );
    let mut canwu = Canwu::new_with_plugins(seed, scenario, &evidence_plugins()).expect("runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let mut run = canwu.into_compacted().expect("compact runtime");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    run
}

/// The canonical limits, with the horizon opt-in when `min_age` is given.
pub fn limits(min_age: Option<SimDuration>) -> ResourceLimitsV1 {
    let mut limits = ResourceLimitsV1::canonical();
    limits.archive_horizon = min_age.map(|min_age| ResourceArchiveHorizonLimitsV1 { min_age });
    limits
}

fn partition(authority: KnowledgeHolderRef) -> CompletionCapacityPartitionV1 {
    CompletionCapacityPartitionV1 {
        authority,
        operation_namespace: NAMESPACE.to_owned(),
        guaranteed_units: 400_000,
        reserved_pending_slots: 8,
        maximum_burst_units: 100_000,
        request_token_capacity: 16,
        request_token_refill_minutes: 1,
        reacquire_cooldown_minutes: 1,
        root_acquisition_cap_per_sim_time: 4,
        guaranteed_max_wait_boundaries: 4,
    }
}

pub fn unit() -> ResourceUnitRevisionId {
    ResourceUnitRevisionId::new("fixture:unit:measure:v1").expect("unit")
}

pub fn resource_revision() -> ResourceDefinitionRevisionId {
    ResourceDefinitionRevisionId::new("fixture:resource:stock:v1").expect("id")
}

/// A root with a source account of the custodian's and room for the leases
/// of the custodian and the second holder.
pub fn world(limits: ResourceLimitsV1) -> ResourceState {
    let mut state = ResourceState::empty(limits).expect("state");
    state
        .install_run_budget(
            RunBudgetRevisionV1 {
                revision: ResourceRevision::INITIAL,
                total_completion_units: 2_000_000,
                shared_pending_slots: 4,
                partitions: vec![partition(holder(CUSTODIAN)), partition(holder(SECOND))],
                semantic_digest: String::new(),
            }
            .seal()
            .expect("budget"),
        )
        .expect("install budget");
    state
        .install_unit(ResourceUnitRevision {
            id: unit(),
            revision: ResourceRevision::INITIAL,
            symbol: "u".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: "0".repeat(64),
        })
        .expect("unit");
    state
        .install_definition(ResourceDefinitionRevision {
            id: resource_revision(),
            resource: ResourceDefinitionId::new("fixture:resource:stock").expect("definition"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: unit(),
            quality: ResourceQualityId::new("fixture:quality:standard").expect("quality"),
            scope: ResourceScopeId::new("fixture:scope:market").expect("scope"),
            effective_from: SimTime::EPOCH,
            effective_until: None,
            process_suitability: BTreeSet::new(),
            semantic_digest: "1".repeat(64),
        })
        .expect("definition");
    state
        .install_opening_account(ResourceAccount {
            id: account("source"),
            revision: ResourceRevision::INITIAL,
            custodian: holder(CUSTODIAN),
            resource_revision: resource_revision(),
            unit_revision: unit(),
            balance: 1_000_000,
            capacity: None,
            protected_floor_policy: None,
            closed: false,
            place_scope: Some(ResourceScopeId::new("fixture:place:depot").expect("place")),
        })
        .expect("account");
    state
}

/// A full-history run of `resource` with both plugins and `store` attached.
pub fn full_run(seed: u64, resource: ResourceState, store: &Store) -> Canwu {
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(CUSTODIAN)),
            EntityRef::Person(PersonId::new(SECOND)),
            EntityRef::Person(PersonId::new(OUTSIDER)),
        ],
    )
    .with_domain_records(resource.into_records().expect("resource records"));
    let mut canwu = Canwu::new_with_plugins(seed, scenario, &plugins()).expect("runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    canwu
}

/// The compacted form of [`full_run`], with `store` attached.
pub fn compact_run(seed: u64, resource: ResourceState, store: &Store) -> CompactedCanwu {
    let mut run = full_run(seed, resource, store)
        .into_compacted()
        .expect("compact runtime");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    run
}

pub fn state(run: &(impl CanwuRun + ?Sized)) -> ResourceState {
    resource_state(run)
        .expect("resource query")
        .expect("resource state")
        .1
}

/// The skip traces of `events`.
pub fn skips(events: &[SimEvent]) -> Vec<ResourceIngressSkipV1> {
    events
        .iter()
        .filter_map(ResourceIngressSkipV1::from_event)
        .collect()
}

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

/// What a test needs of either runtime handle beside [`CanwuRun`].
pub trait Host: CanwuRun + Sized {
    fn settle_request(&mut self, request: BoundaryRequest) -> Result<BoundaryReceipt, CanwuError>;
    /// Seals the settled history; nothing on a full-history run.
    fn seal(&mut self);
    /// Releases evidence; nothing on a full-history run.
    fn release(&mut self);
    fn enqueue_tracked(
        &mut self,
        at: SimTime,
        request: CommandRequest,
    ) -> Result<IngressReceipt, CanwuError>;
    fn attempts(&self) -> &[CommandAttemptRecord];
    fn all_events(&self) -> &[SimEvent];
    fn pins(&self) -> ArchivePinSet;
    fn manifest(&self, store: &Store) -> ArchiveReachabilityManifest;
    fn cache_handle(&self) -> Option<ArchiveObjectCacheHandle>;
    fn set_cache_cap(&mut self, cap: u64);
    fn fork_run(&self) -> Self;
    fn attach(&mut self, store: &Store);
    fn state_hash(&self) -> String;
    fn head_hash(&self) -> Option<String>;
}

macro_rules! host_common {
    () => {
        fn enqueue_tracked(
            &mut self,
            at: SimTime,
            request: CommandRequest,
        ) -> Result<IngressReceipt, CanwuError> {
            self.enqueue_command(at, 0, request)
        }
        fn attempts(&self) -> &[CommandAttemptRecord] {
            self.command_attempts()
        }
        fn all_events(&self) -> &[SimEvent] {
            self.events()
        }
        fn pins(&self) -> ArchivePinSet {
            self.archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
                .expect("the resource archive's pins")
        }
        fn manifest(&self, store: &Store) -> ArchiveReachabilityManifest {
            self.archive_reachability_manifest(
                &[],
                &StatePageRetentionLedger::default(),
                &(),
                store,
            )
            .expect("reachability manifest")
        }
        fn cache_handle(&self) -> Option<ArchiveObjectCacheHandle> {
            self.archive_object_cache()
        }
        fn set_cache_cap(&mut self, cap: u64) {
            self.set_archive_object_cache_bytes(cap);
        }
        fn fork_run(&self) -> Self {
            self.fork()
        }
        fn attach(&mut self, store: &Store) {
            self.set_plugin_archive_object_provider(Arc::new(store.clone()));
        }
        fn state_hash(&self) -> String {
            self.authoritative_state_hash().expect("state hash")
        }
        fn head_hash(&self) -> Option<String> {
            self.boundary_head_hash().map(str::to_owned)
        }
    };
}

impl Host for Canwu {
    fn settle_request(&mut self, request: BoundaryRequest) -> Result<BoundaryReceipt, CanwuError> {
        self.settle_boundary(request)
    }
    fn seal(&mut self) {}
    fn release(&mut self) {}
    host_common!();
}

impl Host for CompactedCanwu {
    fn settle_request(&mut self, request: BoundaryRequest) -> Result<BoundaryReceipt, CanwuError> {
        self.settle_boundary(request)
    }
    fn seal(&mut self) {
        self.seal_evidence().expect("the settled history seals");
    }
    fn release(&mut self) {
        self.release_evidence().expect("the evidence releases");
    }
    host_common!();
}

/// One horizon step that settled: what was prepared and the receipt its
/// commit left.
#[derive(Clone, Debug)]
pub struct Step {
    pub prepared: PreparedResourceArchiveBatchV1,
    pub receipt: ResourceArchiveMaintenanceReceiptV1,
}

impl Step {
    pub fn applied(&self) -> bool {
        self.receipt.disposition == ResourceArchiveMaintenanceDispositionV1::Applied
    }

    pub fn closes(&self) -> bool {
        self.prepared
            .horizon
            .as_ref()
            .is_some_and(|horizon| horizon.closes)
    }
}

/// A run, its store, and the host's bookkeeping.
pub struct Fx<H: Host> {
    pub run: H,
    pub store: Store,
    /// The next tracked command request id.
    pub requests: u64,
    /// The holder's control, as last set.
    pub control: Value,
    /// Pages of applied commits the host drops at the next month end (F372).
    pub pending_drops: BTreeMap<String, BTreeSet<String>>,
    /// The budget of every horizon step.
    pub budget: ResourceArchiveStepBudgetV1,
    /// The candidate limit of every commit.
    pub candidate_limit: usize,
    /// Records applied commits archived, `Outcome` and `Loss` keys apart
    /// from the other kinds (carried copies not counted).
    pub archived_filter_kinds: u64,
    pub archived_other_kinds: u64,
}

impl<H: Host> Fx<H> {
    pub fn new(run: H, store: Store) -> Self {
        Self {
            run,
            store,
            requests: 0,
            control: json!({ "pins": [], "fail": false, "request": null }),
            pending_drops: BTreeMap::new(),
            budget: ResourceArchiveStepBudgetV1::default(),
            candidate_limit: 256,
            archived_filter_kinds: 0,
            archived_other_kinds: 0,
        }
    }

    pub fn now(&self) -> SimTime {
        self.run.time()
    }

    pub fn state(&self) -> ResourceState {
        state(&self.run)
    }

    pub fn horizon(&self) -> Option<ResourceArchiveHorizonStateV1> {
        resource_archive_horizon(&self.run).expect("horizon query")
    }

    pub fn try_settle_at(&mut self, at: SimTime) -> Result<BoundaryReceipt, CanwuError> {
        self.settle_wakes_before(at)?;
        self.run.settle_request(BoundaryRequest::at(at))
    }

    /// Settles a boundary at each pending ingress due before `at`, oldest
    /// first: G-122's contract for a host that steps with raw boundaries
    /// (a demand's expiry wake is canonical ingress, and no boundary may
    /// step past it).
    pub fn settle_wakes_before(&mut self, at: SimTime) -> Result<(), CanwuError> {
        let mut settled: Option<SimTime> = None;
        while let Some(due) = self
            .run
            .pending_ingress()
            .map(|record| record.due_at)
            .filter(|due| *due < at)
            .min()
        {
            // An ingress still due at a time already settled is not a wake
            // this loop can clear: the boundary at `at` reports it.
            if settled.is_some_and(|last| due <= last) {
                break;
            }
            self.run.settle_request(BoundaryRequest::at(due))?;
            settled = Some(due);
        }
        Ok(())
    }

    pub fn settle_at(&mut self, at: SimTime) -> BoundaryReceipt {
        self.try_settle_at(at).expect("the boundary settles")
    }

    pub fn settle(&mut self) -> BoundaryReceipt {
        let at = self.now();
        self.settle_at(at)
    }

    /// A boundary with the daily cadence, in which the holder's phase-7
    /// system runs.
    pub fn settle_daily_at(&mut self, at: SimTime) -> BoundaryReceipt {
        self.settle_wakes_before(at)
            .expect("the boundaries at earlier wakes settle");
        self.run
            .settle_request(BoundaryRequest::at(at).with_cadence(SystemCadence::Daily))
            .expect("the daily boundary settles")
    }

    /// An allocation pass of the outsider under `name`.
    pub fn allocation(&self, name: &str) -> ResourceAllocationRequestV1 {
        ResourceAllocationRequestV1 {
            operation_key: key(name),
            expected_state_revision: self.state().state_revision,
            at: self.now(),
            candidate_limit: 1,
        }
    }

    pub fn enqueue_allocation(&mut self, request: &ResourceAllocationRequestV1) -> IngressReceipt {
        let at = self.now();
        enqueue_resource_allocation(&mut self.run, at, &holder(OUTSIDER), request)
            .expect("allocation enqueues")
    }

    /// Settles one allocation pass of the outsider: one recorded `Outcome`.
    pub fn allocate(&mut self, name: &str) -> ResourceAllocationRequestV1 {
        let request = self.allocation(name);
        self.enqueue_allocation(&request);
        self.settle();
        request
    }

    /// Settles `count` allocation passes of the outsider in one boundary,
    /// named `<prefix>:<n>`: each records an `Outcome` (the first applies,
    /// the others are refused for a stale state revision). Returns the keys
    /// whose outcome the root holds, in order.
    pub fn allocate_batch(&mut self, prefix: &str, count: usize) -> Vec<ResourceOperationKey> {
        let mut keys = Vec::with_capacity(count);
        for index in 0..count {
            let request = self.allocation(&format!("{prefix}:{index}"));
            keys.push(request.operation_key.clone());
            self.enqueue_allocation(&request);
        }
        self.settle();
        let outcomes = self.state().outcomes;
        keys.retain(|key| outcomes.contains_key(key));
        keys
    }

    /// Queues one tracked command, last in its boundary, from `actor`.
    pub fn enqueue_command(&mut self, actor: u64, at: SimTime, command: Command) {
        self.enqueue_command_ahead(actor, at, command, 0);
    }

    /// Queues one tracked command from `actor` behind `ahead` commands the
    /// same boundary admits first: each admission advances the revision.
    pub fn enqueue_command_ahead(&mut self, actor: u64, at: SimTime, command: Command, ahead: u64) {
        self.requests += 1;
        let expected = self.run.revision() + ahead;
        self.run
            .enqueue_tracked(
                at,
                CommandRequest::new(
                    CommandRequestId::new(self.requests),
                    expected,
                    CommandEnvelope::new(Issuer::Actor(PersonId::new(actor)), command).at_time(at),
                ),
            )
            .expect("tracked command ingress");
    }

    /// The last command attempt's outcome.
    pub fn last_attempt(&self) -> CommandAttemptOutcome {
        self.run
            .attempts()
            .last()
            .expect("command attempt")
            .outcome
            .clone()
    }

    /// Submits a tracked resource command from the custodian about itself
    /// and settles it; returns the admission outcome.
    pub fn resource_command(
        &mut self,
        request: ResourceOperationRequestV1,
    ) -> CommandAttemptOutcome {
        let at = self.now();
        self.enqueue_command(
            CUSTODIAN,
            at,
            resource_command(&ResourceCommandV1 {
                subject: holder(CUSTODIAN),
                request,
            })
            .expect("resource command"),
        );
        self.settle();
        let outcome = self.last_attempt();
        if matches!(outcome, CommandAttemptOutcome::Accepted { .. }) {
            self.settle();
        }
        outcome
    }

    /// Queues the holder's command with the current control, last in its
    /// boundary; the next boundary admits it at its start.
    pub fn enqueue_control(&mut self) {
        let at = self.now();
        let command = Command::Plugin {
            plugin: HOLDER_PLUGIN_NAME.to_owned(),
            command: HOLDER_COMMAND.to_owned(),
            payload: self.control.clone(),
        };
        self.enqueue_command(CUSTODIAN, at, command);
    }

    /// Sets the holder's pins (`(pin key, holder label)`) and settles.
    pub fn set_pins(&mut self, pins: &[(String, String)]) {
        self.control["pins"] = json!(
            pins.iter()
                .map(|(key, label)| json!([key, label]))
                .collect::<Vec<_>>()
        );
        self.enqueue_control();
        self.settle();
    }

    /// The holder's pins, as last set.
    pub fn held_pins(&self) -> Vec<(String, String)> {
        pin_pairs(&self.control)
    }

    /// Adds pins to the holder's control and settles.
    pub fn add_pins(&mut self, pins: &[(String, String)]) {
        let mut all = self.held_pins();
        all.extend(pins.iter().cloned());
        self.set_pins(&all);
    }

    /// Makes the holder's pin handler fail, or work again, and settles.
    pub fn set_handler_fails(&mut self, fails: bool) {
        self.control["fail"] = json!(fails);
        self.enqueue_control();
        self.settle();
    }

    /// Asks the holder to hold `keys` in the first daily boundary at or
    /// after `due`, under `id`; settles the command.
    pub fn request_holding(
        &mut self,
        id: &str,
        keys: &[ResourceTerminalRecordKeyV1],
        label: &str,
        due: SimTime,
    ) {
        self.control["request"] = json!({
            "id": id,
            "keys": keys,
            "holder": label,
            "due": due.as_minutes(),
        });
        self.enqueue_control();
        self.settle();
    }

    /// Archives every hot candidate the limit allows in one ordinary commit
    /// and acknowledges it.
    pub fn commit(&mut self) -> PreparedResourceArchiveBatchV1 {
        let hot = self.state();
        let count = hot
            .terminal_archive_candidates
            .len()
            .min(self.candidate_limit);
        let prepared = hot
            .prepare_resource_archive(count, &self.store)
            .expect("prepare an ordinary commit");
        let receipt = enqueue_resource_archive(&mut self.run, &prepared, &self.store)
            .expect("the commit enqueues");
        self.settle();
        let applied = self.receipt_of(&receipt.retention_handle_id).disposition
            == ResourceArchiveMaintenanceDispositionV1::Applied;
        finalize_resource_archive_retention(&mut self.run, &self.store, &receipt)
            .expect("the retention finalizes");
        self.settle();
        if applied {
            self.note_drops(&prepared);
        }
        prepared
    }

    /// Ordinary commits until no hot candidate is left but the last
    /// commit's own receipt.
    pub fn commit_all(&mut self) {
        while self.state().terminal_archive_candidates.len() > 1 {
            self.commit();
        }
    }

    /// Records an applied commit's host drops (F372). Pages are
    /// content-addressed, so a later commit can write a page an earlier one
    /// superseded again: a prune that collapses a page into its parent
    /// supersedes its untouched siblings, and a later split rebuilds them
    /// with the same ids. A page this commit writes is therefore no longer
    /// a pending drop (G-140 fix pass 3).
    pub fn note_drops(&mut self, prepared: &PreparedResourceArchiveBatchV1) {
        for (namespace, written) in [
            (
                RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
                prepared.lookup_pages.keys().collect::<Vec<_>>(),
            ),
            (
                RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
                prepared.filter_pages.keys().collect::<Vec<_>>(),
            ),
        ] {
            if let Some(pending) = self.pending_drops.get_mut(namespace) {
                for id in written {
                    pending.remove(id);
                }
            }
        }
        for record in &prepared.selected {
            if matches!(
                record,
                ResourceTerminalRecordKeyV1::Outcome(_) | ResourceTerminalRecordKeyV1::Loss(_)
            ) {
                self.archived_filter_kinds += 1;
            } else {
                self.archived_other_kinds += 1;
            }
        }
        self.pending_drops
            .entry(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned())
            .or_default()
            .extend(prepared.superseded_lookup_pages.iter().cloned());
        self.pending_drops
            .entry(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE.to_owned())
            .or_default()
            .extend(prepared.superseded_filter_pages.iter().cloned());
    }

    /// The receipt of the commit whose handle is `handle_id`.
    pub fn receipt_of(&self, handle_id: &str) -> ResourceArchiveMaintenanceReceiptV1 {
        self.state()
            .archive_maintenance_receipts
            .values()
            .find(|receipt| receipt.retention_handle_id == handle_id)
            .cloned()
            .expect("the commit's receipt")
    }

    /// Prepares the next horizon step with the run's pins at its committed
    /// cut, or `None` when nothing is due.
    pub fn prepare_step(
        &self,
        open: bool,
        cut: Option<u64>,
    ) -> Option<PreparedResourceArchiveBatchV1> {
        let pins = self.run.pins();
        self.state()
            .prepare_resource_archive_horizon(
                self.candidate_limit,
                self.budget,
                open,
                &self.store,
                self.now(),
                cut,
                &pins,
            )
            .expect("prepare a horizon step")
    }

    /// Enqueues a prepared step, then `before_settle` (which may queue
    /// further ingress, last of all a holder command), settles the step's
    /// boundary, and acknowledges its retention.
    pub fn apply_step_with(
        &mut self,
        prepared: PreparedResourceArchiveBatchV1,
        before_settle: impl FnOnce(&mut Self),
    ) -> Step {
        let ingress = enqueue_resource_archive(&mut self.run, &prepared, &self.store)
            .expect("the step enqueues");
        before_settle(self);
        self.settle();
        let receipt = self.receipt_of(&ingress.retention_handle_id);
        finalize_resource_archive_retention(&mut self.run, &self.store, &ingress)
            .expect("the retention finalizes");
        self.settle();
        let step = Step { prepared, receipt };
        if step.applied() {
            self.note_drops(&step.prepared);
        }
        step
    }

    pub fn apply_step(&mut self, prepared: PreparedResourceArchiveBatchV1) -> Step {
        self.apply_step_with(prepared, |_| {})
    }

    /// One horizon step, or `None` when nothing is due.
    pub fn step(&mut self, open: bool, cut: Option<u64>) -> Option<Step> {
        let prepared = self.prepare_step(open, cut)?;
        Some(self.apply_step(prepared))
    }

    /// Opens an advance (with `cut`, or the default) and steps until it
    /// closes; returns its steps, or none when no line can be drawn.
    pub fn advance(&mut self, cut: Option<u64>) -> Vec<Step> {
        let mut steps = Vec::new();
        let Some(first) = self.step(true, cut) else {
            return steps;
        };
        assert!(first.applied(), "{:?}", first.receipt.horizon_refusal);
        let mut closed = first.closes();
        steps.push(first);
        while !closed {
            let step = self
                .step(false, None)
                .expect("an open advance has a next step");
            assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
            closed = step.closes();
            steps.push(step);
        }
        steps
    }

    /// Prune steps until the pass ends.
    pub fn prune_all(&mut self) -> Vec<Step> {
        let mut steps = Vec::new();
        while self
            .horizon()
            .is_some_and(|horizon| horizon.prune.is_some())
        {
            let step = self
                .step(false, None)
                .expect("an open pass has a next step");
            assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
            steps.push(step);
        }
        steps
    }

    /// The F372 drops: deletes the superseded pages of applied commits.
    pub fn drop_superseded(&mut self) {
        for (namespace, ids) in std::mem::take(&mut self.pending_drops) {
            for id in ids {
                self.store.swap(&namespace, &id, None);
            }
        }
    }

    /// The host's lookup of an `Outcome` key.
    pub fn outcome_answer(
        &self,
        operation_key: &ResourceOperationKey,
    ) -> ResourceArchivedRecordV1<ResourceOperationOutcome> {
        archived_resource_operation_outcome(&self.state(), &self.store, operation_key)
            .expect("authenticated lookup")
    }

    /// The host's lookup of any terminal key.
    pub fn record_answer(
        &self,
        record: &ResourceTerminalRecordKeyV1,
    ) -> ResourceArchivedRecordV1<ResourceTerminalArchiveRecordV1> {
        archived_resource_terminal_record(&self.state(), &self.store, record)
            .expect("authenticated lookup")
    }

    /// The month-end durable save of the host: the F372 drops, a release, a
    /// continuation checkpoint, its manifest and floor.
    pub fn save(&mut self) -> Save
    where
        H: Continuable,
    {
        self.drop_superseded();
        self.run.seal();
        self.run.release();
        let (checkpoint, hash) = self.run.checkpoint_with_hash();
        Save {
            checkpoint,
            hash,
            manifest: self.run.manifest(&self.store),
            floor: resource_archive_sweep_floor(&self.run).expect("the run's floor"),
            state: self.state(),
        }
    }

    /// The month's sweep over the save's and the live run's manifests, at
    /// the lower of their floors (§7).
    pub fn sweep(&mut self, save: &Save) -> BTreeMap<String, BTreeSet<String>> {
        let mut manifest = save.manifest.clone();
        manifest.merge(self.run.manifest(&self.store));
        let live = resource_archive_sweep_floor(&self.run).expect("the live floor");
        let floor = ArchiveSweepFloorV1::lowest([&save.floor, &live]);
        self.store.sweep(&manifest, &floor)
    }
}

/// A runtime handle whose continuation checkpoint a host can save.
pub trait Continuable: Host {
    fn checkpoint_with_hash(&self) -> (canwu_api::ContinuationCheckpoint, String);
}

impl Continuable for CompactedCanwu {
    fn checkpoint_with_hash(&self) -> (canwu_api::ContinuationCheckpoint, String) {
        self.continuation_checkpoint()
            .expect("continuation checkpoint")
    }
}

impl Continuable for Canwu {
    fn checkpoint_with_hash(&self) -> (canwu_api::ContinuationCheckpoint, String) {
        self.continuation_checkpoint()
            .expect("continuation checkpoint")
    }
}

/// A durable save: its checkpoint, the hash stored beside it, its manifest
/// and its floor, taken when it was written.
#[derive(Clone)]
pub struct Save {
    pub checkpoint: canwu_api::ContinuationCheckpoint,
    pub hash: String,
    pub manifest: ArchiveReachabilityManifest,
    pub floor: ArchiveSweepFloorV1,
    pub state: ResourceState,
}

impl Save {
    /// Restores the save with `store` attached.
    pub fn restore(&self, store: &Store) -> Result<CompactedCanwu, CanwuError> {
        let mut run = CompactedCanwu::from_continuation_checkpoint_verified(
            self.checkpoint.clone(),
            &self.hash,
            &plugins(),
        )?;
        run.set_plugin_archive_object_provider(Arc::new(store.clone()));
        Ok(run)
    }
}

/// The ids of every filter page reachable from `root` in `store`, and the
/// leaf entries of the filter, in order.
pub fn filter_tree(store: &Store, root: Option<&str>) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut pages = BTreeSet::new();
    let mut entries = BTreeSet::new();
    let mut pending: Vec<String> = root.map(str::to_owned).into_iter().collect();
    while let Some(id) = pending.pop() {
        let bytes = store
            .get(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id)
            .unwrap_or_else(|| panic!("filter page {id} is stored"));
        let page: ResourceArchiveFilterPageV1 =
            serde_json::from_slice(&bytes).expect("a filter page decodes");
        pages.insert(id);
        match page {
            ResourceArchiveFilterPageV1::Leaf(leaf) => entries.extend(leaf.entries),
            ResourceArchiveFilterPageV1::Interior(interior) => {
                pending.extend(interior.zero);
                pending.extend(interior.one);
            }
        }
    }
    (pages, entries)
}

/// The marked objects of `namespace` in `manifest`.
pub fn marked(manifest: &ArchiveReachabilityManifest, namespace: &str) -> BTreeSet<String> {
    manifest
        .plugin_objects
        .get(namespace)
        .cloned()
        .unwrap_or_default()
}

/// The stale-entry and filter audits of a run's root against `store`, as
/// the checked restore wrappers run them.
pub fn audit(run: &(impl CanwuRun + ?Sized), store: &Store) -> Result<(), CanwuError> {
    validate_resource_runtime_with_archive_store(run, store)
}

/// A clone of `state` with the horizon opt-in: the limit of `min_age`.
pub fn with_horizon(mut state: ResourceState, min_age: SimDuration) -> ResourceState {
    state.limits.archive_horizon = Some(ResourceArchiveHorizonLimitsV1 { min_age });
    state
}

// ---------------------------------------------------------------------------
// Completion leases
// ---------------------------------------------------------------------------

/// The acquisition identity of the fixture's lease under `suffix`.
pub fn acquisition(suffix: &str) -> CompletionLeaseAcquisitionId {
    CompletionLeaseAcquisitionId::new(format!("fixture:lease:{suffix}")).expect("acquisition")
}

/// The identity the next boundary of `run` settles under.
pub fn next_boundary(run: &CompactedCanwu) -> u64 {
    run.boundaries()
        .last()
        .map_or(1, |boundary| boundary.id.get().saturating_add(1))
}

/// A single-step lease of the custodian under `suffix`, eligible at `at`,
/// locking `targets` (its exact evidence being the external records among
/// them), for `operation_key`, bound to the batch `members` or, when empty,
/// to `binding`.
pub fn lease_of(
    suffix: &str,
    operation_key: ResourceOperationKey,
    targets: &[CompletionLockedTargetV1],
    at: SimTime,
    members: Vec<CompletionBatchMemberV1>,
    binding: Option<CompletionOperationBindingV1>,
    current_boundary: u64,
) -> ResourceCompletionOperationV1 {
    let receipts = if members.is_empty() {
        MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE
    } else {
        batch_lease_can_fit(&members).unwrap_or(MAX_BATCH_COMPLETION_RECEIPTS)
    };
    let envelope = EligibilityEnvelopeV1::new(
        targets
            .iter()
            .filter_map(|target| match target {
                CompletionLockedTargetV1::ExternalRecord { version } => Some(version.clone()),
                _ => None,
            })
            .collect(),
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    let envelope = if members.is_empty() {
        binding.map_or(Ok(envelope.clone()), |binding| envelope.bound_to(binding))
    } else {
        envelope.bound_to_batch(members)
    }
    .expect("bound envelope");
    ResourceCompletionOperationV1::SingleStepLease(SingleStepCompletionLeaseV1 {
        lease: RequestCompletionLeaseV1 {
            id: acquisition(suffix),
            operation_key,
            holder: holder(CUSTODIAN),
            operation_namespace: NAMESPACE.to_owned(),
            eligibility_time: at,
            eligibility_envelope: envelope,
            recipe: CompletionCapacityRecipeV1 {
                receipts,
                mutations: 2,
                reports_per_holder: 0,
                holders: 0,
                bytes: 1_024,
            },
            expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
            policy_class: CompletionPolicyClassV1::Guaranteed,
        },
        grant_id: CompletionCapacityGrantId::new(format!("fixture:grant:{suffix}")).expect("grant"),
        target_versions: targets.to_vec(),
        current_boundary,
    })
}

/// Settles `lease` at the run's time and returns its activation
/// certificate.
pub fn activate(
    fx: &mut Fx<CompactedCanwu>,
    suffix: &str,
    lease: &ResourceCompletionOperationV1,
) -> CompletionLeaseActivationCertificateV1 {
    let at = fx.now();
    enqueue_resource_completion_operation(&mut fx.run, at, lease).expect("completion ingress");
    fx.settle();
    let state = fx.state();
    let outcome = &state.outcomes[&lease.operation_key()];
    assert_eq!(
        outcome.status,
        ResourceOperationStatus::Applied,
        "{:?}",
        outcome.rejection_reason
    );
    state.completion_leases.certificates[&acquisition(suffix)].clone()
}
