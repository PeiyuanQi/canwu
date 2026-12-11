//! Downstream gap G-122: a demand expires at its `expires_at` instant whether
//! or not an allocation pass runs.
//!
//! The opening root holds a demand of 100 that an allocation pass split over
//! two accounts and a consumption filled 40 of; the other 60 stay reserved.
//!
//! - The host queues the wake for the opening demand once
//!   ([`enqueue_resource_demand_expiry_wake`]); the boundary at the instant
//!   admits the wake alone, no allocation pass, and the demand reads
//!   `Expired` with its 40 kept and its reservation released, as an
//!   allocation pass at the same instant leaves it. A restored run and a
//!   fork keep the wake, and an exact replay agrees.
//! - Without the wake, the opening demand expires at the first boundary the
//!   lifecycle runs in after its instant.
//! - Demands submitted, cancelled, and amended in the run move the earliest
//!   instant: the plugin keeps one wake, at the earliest instant, and
//!   withdraws the one a cancellation or an amendment superseded.
//! - 300 demands that expire at one instant: what the archive room holds
//!   expires at the instant, the rest in the boundary of the archive commit
//!   that makes room, with no timed retry in between; a loaded run queues no
//!   wake for them. Under a small budget, the rest expire in the next
//!   boundary at the same instant.
//! - A closure that can never fit the room, or one larger than the room
//!   left, does not hold back the smaller demands behind it; the larger one
//!   expires in the boundary of the archive commit that makes room.
//! - A sweep past the byte cap takes its expiries back and its boundary
//!   settles with a `root_limit` deferral.
//! - A demand whose closure an open transfer holds expires even while the
//!   archive room is full.
//! - A fresh run with an overdue opening demand gets one wake at its time.
//!
//! Demands left due for want of room are traced by
//! [`RESOURCE_DEMAND_EXPIRY_DEFERRED_EVENT`], never by a packet skip.
//!
//! `typed_consumption_provider.rs` holds the consumption at the instant.

use canwu_api::{
    BoundaryRequest, Canwu, CanwuError, CanwuRun, CommandEnvelope, CommandRequest,
    CommandRequestId, CompactedCanwu, DomainRecord, DomainRecordClass, DomainRecordLifecycle,
    DomainRecordRef, DomainRecordSchema, DomainRecordType, DomainRecordVersionRef,
    DomainRecordVersionSource, DomainValueKindClass, EntityRef, IngressClass, IngressPayload,
    Issuer, KnowledgeHolderRef, PayloadSchema, PersonId, PluginIngressDescriptor,
    PluginIngressRequest, PluginRegistrar, Scenario, SimDuration, SimTime, SimulationPlugin,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

const NAMESPACE: &str = "fixture.resource";
const EVIDENCE_NAMESPACE: &str = "fixture.provider";
const CUSTODIAN: u64 = 1;
const TICK_PLUGIN: &str = "fixture-tick";
const TICK_INGRESS: &str = "tick_v1";

fn holder() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(CUSTODIAN))
}

fn minute(value: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::minutes(value)
}

/// The partly filled demand's instant.
fn expiry() -> SimTime {
    minute(600)
}

fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}

fn account(name: &str) -> ResourceAccountId {
    ResourceAccountId::new(format!("fixture:account:{name}")).expect("account")
}

fn demand_id(name: &str) -> ResourceDemandId {
    ResourceDemandId::new(format!("fixture:demand:{name}")).expect("demand")
}

fn unit() -> ResourceUnitRevisionId {
    ResourceUnitRevisionId::new("fixture:unit:measure:v1").expect("unit")
}

fn resource() -> ResourceDefinitionRevisionId {
    ResourceDefinitionRevisionId::new("fixture:resource:stock:v1").expect("resource")
}

fn consumer_evidence() -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new(EVIDENCE_NAMESPACE, "evidence", "consumer"),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}

fn evidence_record(version: &DomainRecordVersionRef) -> DomainRecord {
    DomainRecord {
        reference: version.record.clone(),
        owner: "fixture-provider".to_owned(),
        class: DomainRecordClass::Record,
        version: version.version,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({ "evidence": version.record.id }),
        references: Vec::new(),
    }
}

/// Owner of the record the consumption cites.
struct EvidenceRecord;

impl DomainRecordType for EvidenceRecord {
    type Payload = serde_json::Value;
    type Class = DomainValueKindClass;
    const NAMESPACE: &'static str = EVIDENCE_NAMESPACE;
    const NAME: &'static str = "evidence";
}

struct EvidencePlugin;

impl SimulationPlugin for EvidencePlugin {
    fn name(&self) -> &'static str {
        "fixture-provider"
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000f5"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::for_record::<EvidenceRecord>();
        schema.payload_schema = PayloadSchema::Any;
        registrar.register_record_schema(schema)
    }
}

/// Owns one ingress type and no system: a tick makes a boundary event-bearing
/// with nothing due for the resource plugin.
struct TickPlugin;

impl SimulationPlugin for TickPlugin {
    fn name(&self) -> &'static str {
        TICK_PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000f3"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        registrar.register_ingress(PluginIngressDescriptor {
            name: TICK_INGRESS.to_owned(),
            description: "Make one boundary event-bearing".to_owned(),
            class: IngressClass::Information,
            payload_schema: PayloadSchema::Any,
        })
    }
}

fn applied(state: &mut ResourceState, request: &ResourceOperationRequestV1) {
    let outcome = state.apply_operation(request).expect("operation");
    assert_eq!(
        outcome.status,
        ResourceOperationStatus::Applied,
        "{:?}",
        outcome.rejection_reason
    );
}

/// A demand of the custodian on its two accounts, open from the epoch.
fn demand(name: &str, requested: u64, expires_at: SimTime) -> ResourceDemand {
    ResourceDemand {
        id: demand_id(name),
        revision: ResourceRevision::INITIAL,
        requester: holder(),
        source_policy: ResourceDemandSourcePolicyV1::ExactAccounts(vec![
            account("left"),
            account("right"),
        ]),
        resource_revision: resource(),
        unit_revision: unit(),
        requested,
        fulfilled: 0,
        minimum_useful: 1,
        partial_fulfillment: PartialFulfillmentPolicy::AcceptPartial,
        alternative_group: None,
        due_at: SimTime::EPOCH,
        expires_at,
        priority: 1,
        tie_break: ResourceTieBreakKey::new(format!("fixture:tie:{name}")).expect("tie"),
        admitted_sequence: 0,
        protected_floor_policy: None,
        protection_override_class: None,
        status: DemandStatus::Open,
        rejection_reason: None,
    }
}

/// A root under `limits` with a run budget for the custodian, and its two
/// accounts of 40 and 60.
fn base(limits: ResourceLimitsV1) -> ResourceState {
    let mut state = ResourceState::empty(limits).expect("state");
    state
        .install_run_budget(
            RunBudgetRevisionV1 {
                revision: ResourceRevision::INITIAL,
                total_completion_units: 1_000_000,
                shared_pending_slots: 4,
                partitions: vec![CompletionCapacityPartitionV1 {
                    authority: holder(),
                    operation_namespace: NAMESPACE.to_owned(),
                    guaranteed_units: 400_000,
                    reserved_pending_slots: 8,
                    maximum_burst_units: 100_000,
                    request_token_capacity: 16,
                    request_token_refill_minutes: 1,
                    reacquire_cooldown_minutes: 1,
                    root_acquisition_cap_per_sim_time: 4,
                    guaranteed_max_wait_boundaries: 4,
                }],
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
            id: resource(),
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
    for (name, balance) in [("left", 40), ("right", 60)] {
        state
            .install_opening_account(ResourceAccount {
                id: account(name),
                revision: ResourceRevision::INITIAL,
                custodian: holder(),
                resource_revision: resource(),
                unit_revision: unit(),
                balance,
                capacity: None,
                protected_floor_policy: None,
                closed: false,
                place_scope: None,
            })
            .expect("account");
    }
    state
}

/// The opening root: two accounts of 40 and 60, and a demand of 100 that an
/// allocation pass reserved on both and a consumption of the left leg filled
/// 40 of. The right leg's 60 stay reserved.
#[allow(clippy::too_many_lines)]
fn opening() -> ResourceState {
    let mut state = base(ResourceLimitsV1::canonical());
    applied(
        &mut state,
        &ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
            operation_key: key("fixture:submit:partial"),
            demand: demand("partial", 100, expiry()),
        }),
    );
    let revision = state.state_revision;
    applied(
        &mut state,
        &ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key("fixture:allocate:opening"),
            expected_state_revision: revision,
            at: SimTime::EPOCH,
            candidate_limit: 4,
        }),
    );
    // A single-step lease and the consumption of the left leg under it.
    let leg = state
        .allocation_legs
        .values()
        .find(|leg| leg.account == account("left"))
        .cloned()
        .expect("left leg");
    let account_revision = state.accounts[&leg.account].revision;
    let targets = vec![
        CompletionLockedTargetV1::Account {
            id: leg.account.clone(),
            revision: account_revision,
        },
        CompletionLockedTargetV1::AllocationLeg {
            id: leg.id.clone(),
            revision: leg.revision,
        },
        CompletionLockedTargetV1::Demand {
            id: leg.demand.clone(),
            revision: leg.demand_revision,
        },
        CompletionLockedTargetV1::ExternalRecord {
            version: consumer_evidence(),
        },
    ];
    let consume_key = key("fixture:consume:left");
    let acquisition = CompletionLeaseAcquisitionId::new("fixture:lease:left").expect("acquisition");
    applied(
        &mut state,
        &ResourceOperationRequestV1::Completion(ResourceCompletionOperationV1::SingleStepLease(
            SingleStepCompletionLeaseV1 {
                lease: RequestCompletionLeaseV1 {
                    id: acquisition.clone(),
                    operation_key: consume_key.clone(),
                    holder: holder(),
                    operation_namespace: NAMESPACE.to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope: EligibilityEnvelopeV1::new(
                        vec![consumer_evidence()],
                        BTreeMap::new(),
                        BTreeSet::new(),
                        Vec::new(),
                        Vec::new(),
                    )
                    .expect("envelope"),
                    recipe: CompletionCapacityRecipeV1 {
                        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
                        mutations: 2,
                        reports_per_holder: 0,
                        holders: 0,
                        bytes: 1_024,
                    },
                    expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                },
                grant_id: CompletionCapacityGrantId::new("fixture:grant:left").expect("grant"),
                target_versions: targets,
                current_boundary: 1,
            },
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition].clone();
    applied(
        &mut state,
        &ResourceOperationRequestV1::Consume(ResourceConsumptionRequestV1 {
            operation_key: consume_key,
            consumption_id: ResourceConsumptionId::new("fixture:consumption:left")
                .expect("consumption"),
            allocation: (&leg).into(),
            expected_account_revision: account_revision,
            consumer_evidence: consumer_evidence(),
            at: SimTime::EPOCH,
            completion_certificate: certificate,
        }),
    );
    let partial = &state.demands[&demand_id("partial")];
    assert_eq!(partial.status, DemandStatus::PartiallyFulfilled);
    assert_eq!(partial.fulfilled, 40);
    assert_eq!(
        state
            .account_quantities(&account("right"))
            .expect("right")
            .reserved,
        60
    );
    state.validate().expect("opening root");
    state
}

fn plugins<'a>(
    evidence: &'a EvidencePlugin,
    tick: &'a TickPlugin,
    resource: &'a ResourcePlugin,
) -> [&'a dyn SimulationPlugin; 3] {
    [evidence, tick, resource]
}

fn state(run: &(impl canwu_api::CanwuRun + ?Sized)) -> ResourceState {
    resource_state(run)
        .expect("resource query")
        .expect("resource root")
        .1
}

/// The resource records `canwu` holds, by reference.
fn resource_records(canwu: &Canwu) -> BTreeMap<String, DomainRecord> {
    canwu
        .domain_records()
        .filter(|record| record.owner == PLUGIN_NAME)
        .map(|record| (record.reference.to_string(), record.clone()))
        .collect()
}

/// Settles boundaries at the current instant until no ingress is due by it.
fn settle_due_now(canwu: &mut Canwu) {
    loop {
        let now = canwu.time();
        if !canwu.pending_ingress().any(|ingress| ingress.due_at <= now) {
            return;
        }
        canwu
            .settle_boundary(BoundaryRequest::at(now))
            .expect("the boundary settles");
    }
}

/// The instants of the demand expiry wakes the run holds, in queue order.
fn pending_wakes(run: &(impl CanwuRun + ?Sized)) -> Vec<SimTime> {
    run.pending_ingress()
        .filter(|ingress| {
            matches!(
                &ingress.payload,
                IngressPayload::Plugin { plugin, packet_type, .. }
                    if plugin == PLUGIN_NAME && packet_type == RESOURCE_DEMAND_EXPIRY_WAKE_INGRESS
            )
        })
        .map(|ingress| ingress.due_at)
        .collect()
}

/// A run of the opening root under `plugins`.
fn opening_run(plugins: &[&dyn SimulationPlugin]) -> Canwu {
    let mut records = opening().into_records().expect("the root persists");
    records.push(evidence_record(&consumer_evidence()));
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![EntityRef::Person(PersonId::new(CUSTODIAN))],
    )
    .with_domain_records(records);
    Canwu::new_with_plugins(122, scenario, plugins).expect("runtime")
}

/// Sends `request` as a tracked command of the custodian at `at`, and
/// settles every boundary due by then.
fn command(canwu: &mut Canwu, id: u64, at: SimTime, request: ResourceOperationRequestV1) {
    let command = CommandRequest::new(
        CommandRequestId::new(id),
        canwu.revision(),
        CommandEnvelope::new(
            Issuer::Actor(PersonId::new(CUSTODIAN)),
            resource_command(&ResourceCommandV1 {
                subject: holder(),
                request,
            })
            .expect("command"),
        )
        .at_time(at),
    );
    canwu
        .enqueue_command(at, 0, command)
        .expect("tracked command");
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .expect("the command's boundary settles");
    settle_due_now(canwu);
}

/// A tracked submission of a demand of 1 named `name` that expires at
/// `expires_at`.
fn submit(name: &str, expires_at: SimTime) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
        operation_key: key(&format!("fixture:submit:{name}")),
        demand: demand(name, 1, expires_at),
    })
}

/// Queues a tick at `at`: an event-bearing boundary with nothing for the
/// resource plugin.
fn tick(canwu: &mut Canwu, at: SimTime) {
    canwu
        .enqueue_plugin_ingress(PluginIngressRequest::new(
            TICK_PLUGIN,
            TICK_INGRESS,
            at,
            serde_json::json!({}),
        ))
        .expect("tick");
}

/// The partly filled demand after its expiry: `Expired` with its 40 kept,
/// its right leg and reservation expired, and the right account's 60 free.
fn assert_partial_expired(root: &ResourceState) {
    let partial = &root.demands[&demand_id("partial")];
    assert_eq!(partial.status, DemandStatus::Expired);
    assert_eq!(partial.fulfilled, 40, "the filled part is kept");
    let right_leg = root
        .allocation_legs
        .values()
        .find(|leg| leg.demand == partial.id && leg.account == account("right"))
        .expect("right leg");
    assert_eq!(right_leg.status, AllocationLegStatus::Expired);
    assert_eq!(
        root.reservations[&right_leg.reservation].status,
        ReservationStatus::Expired
    );
    let right = root
        .account_quantities(&account("right"))
        .expect("right account");
    assert_eq!((right.reserved, right.available), (0, 60));
}

/// CM Design's tests (a) and (b): the opening demand reads `Expired`, its
/// filled quantity unchanged, at the boundary of its instant, which admits
/// nothing but the wake.
#[test]
#[allow(clippy::too_many_lines)]
fn a_partly_filled_demand_reads_expired_at_its_instant_without_an_allocation_pass() {
    let evidence = EvidencePlugin;
    let tick_plugin = TickPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins = plugins(&evidence, &tick_plugin, &resource_plugin);
    let mut canwu = opening_run(&plugins);

    // No settlement has moved the opening demand's instant, so the host
    // queues its wake once. A second call finds it pending.
    assert!(pending_wakes(&canwu).is_empty());
    assert!(
        enqueue_resource_demand_expiry_wake(&mut canwu)
            .expect("the wake queues")
            .is_some()
    );
    assert!(
        enqueue_resource_demand_expiry_wake(&mut canwu)
            .expect("the wake is pending")
            .is_none()
    );
    assert_eq!(pending_wakes(&canwu), vec![expiry()]);

    // Save before the expiry, and fork. The restored run keeps the wake, so
    // the call after a load queues nothing.
    let (checkpoint, hash) = canwu
        .continuation_checkpoint()
        .expect("the continuation checkpoint builds");
    let mut restored =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
            .expect("the run restores");
    let mut fork = canwu.fork();
    assert_eq!(restored.checkpoint_hash(), canwu.checkpoint_hash());
    assert_eq!(pending_wakes(&restored), vec![expiry()]);
    assert!(
        enqueue_resource_demand_expiry_wake(&mut restored)
            .expect("the restored wake is pending")
            .is_none()
    );

    // A boundary before the instant, with the wake pending, changes no
    // resource record and leaves the wake where it is.
    let records_before = resource_records(&canwu);
    tick(&mut canwu, minute(599));
    canwu
        .settle_boundary(BoundaryRequest::at(minute(599)))
        .expect("the quiet boundary settles");
    assert_eq!(resource_records(&canwu), records_before);
    assert_eq!(pending_wakes(&canwu), vec![expiry()]);

    // The next boundary is at the instant itself, and admits nothing but the
    // wake: no allocation pass runs.
    canwu
        .settle_boundary(BoundaryRequest::at(expiry()))
        .expect("the expiry's boundary settles");
    let root = state(&canwu);
    assert_partial_expired(&root);
    let partial = &root.demands[&demand_id("partial")];
    assert_eq!(
        root.outcomes
            .values()
            .filter(|outcome| outcome.kind == ResourceOperationKind::Allocate)
            .count(),
        1,
        "only the opening allocation pass has an outcome"
    );
    assert!(root.demand_expiry_index.is_empty());
    assert!(pending_wakes(&canwu).is_empty(), "no wake is left behind");
    assert_ne!(
        resource_records(&canwu),
        records_before,
        "the expiry wrote the root"
    );

    // The same demand, its reservations, its legs, and its accounts as an
    // allocation pass at the same instant leaves them.
    let mut passed = opening();
    let revision = passed.state_revision;
    applied(
        &mut passed,
        &ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key("fixture:allocate:at-expiry"),
            expected_state_revision: revision,
            at: expiry(),
            candidate_limit: 4,
        }),
    );
    assert_eq!(passed.demands[&partial.id], *partial);
    for (id, leg) in root
        .allocation_legs
        .iter()
        .filter(|(_, leg)| leg.demand == partial.id)
    {
        assert_eq!(passed.allocation_legs[id], *leg);
        assert_eq!(
            passed.reservations[&leg.reservation],
            root.reservations[&leg.reservation]
        );
    }
    for name in ["left", "right"] {
        assert_eq!(
            passed.account_quantities(&account(name)).expect("passed"),
            root.account_quantities(&account(name)).expect("swept")
        );
    }

    // The restored run and the fork expire the demand the same way.
    restored
        .settle_boundary(BoundaryRequest::at(expiry()))
        .expect("the restored run settles the expiry");
    fork.settle_boundary(BoundaryRequest::at(expiry()))
        .expect("the fork settles the expiry");
    assert_eq!(state(&restored).demands[&partial.id], *partial);
    assert_eq!(state(&fork).demands[&partial.id], *partial);
    assert_eq!(restored.checkpoint_hash(), fork.checkpoint_hash());

    // An exact replay of the same inputs reaches the same state.
    let replayed =
        replay_resource_from_journal(&plugins, &canwu.replay_journal()).expect("exact replay");
    assert_eq!(replayed.snapshot(), canwu.snapshot());
    assert_eq!(replayed.checkpoint_hash(), canwu.checkpoint_hash());
}

/// Without its wake, an opening demand reads `Expired` at the first boundary
/// the lifecycle runs in after its instant, here one that admits a tick of
/// another plugin and nothing for the resource plugin.
#[test]
fn an_opening_demand_without_a_wake_expires_at_the_next_lifecycle_boundary() {
    let evidence = EvidencePlugin;
    let tick_plugin = TickPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins = plugins(&evidence, &tick_plugin, &resource_plugin);
    let mut canwu = opening_run(&plugins);
    tick(&mut canwu, minute(700));
    canwu
        .settle_boundary(BoundaryRequest::at(minute(700)))
        .expect("the tick's boundary settles");
    assert_partial_expired(&state(&canwu));
    assert!(pending_wakes(&canwu).is_empty());
}

/// Each move of the earliest expiry instant leaves one wake, at the new
/// instant: a submission that moves it earlier adds one, a cancellation or an
/// amendment that moves it later withdraws the superseded one and leaves no
/// key at the old instant, and each wake's boundary moves it on.
#[test]
fn a_moved_earliest_expiry_instant_leaves_one_wake() {
    let evidence = EvidencePlugin;
    let tick_plugin = TickPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins = plugins(&evidence, &tick_plugin, &resource_plugin);
    let mut canwu = opening_run(&plugins);

    command(&mut canwu, 1, SimTime::EPOCH, submit("early", minute(120)));
    assert_eq!(pending_wakes(&canwu), vec![minute(120)]);
    // A later instant does not move the earliest one.
    command(&mut canwu, 2, SimTime::EPOCH, submit("middle", minute(300)));
    assert_eq!(pending_wakes(&canwu), vec![minute(120)]);

    // Cancelling the earliest demand moves the instant to 300: the wake at
    // 120 is withdrawn, so the run steps past 120 without a boundary there.
    let revision = state(&canwu).demands[&demand_id("early")].revision;
    command(
        &mut canwu,
        3,
        minute(10),
        ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
            operation_key: key("fixture:cancel:early"),
            demand: demand_id("early"),
            expected_demand_revision: revision,
        }),
    );
    assert_eq!(pending_wakes(&canwu), vec![minute(300)]);
    assert!(!state(&canwu).demand_expiry_index.contains_key(&minute(120)));

    // Amending the middle demand to expire at 400 moves the instant again:
    // the wake at 300 is withdrawn, and no key is left at 300.
    let revision = state(&canwu).demands[&demand_id("middle")].revision;
    command(
        &mut canwu,
        4,
        minute(20),
        ResourceOperationRequestV1::AmendDemand(ResourceAmendDemandRequestV1 {
            operation_key: key("fixture:amend:middle"),
            expected_demand_revision: revision,
            replacement: demand("middle", 1, minute(400)),
        }),
    );
    assert_eq!(pending_wakes(&canwu), vec![minute(400)]);
    assert!(!state(&canwu).demand_expiry_index.contains_key(&minute(300)));

    canwu
        .settle_boundary(BoundaryRequest::at(minute(400)))
        .expect("the wake's boundary settles");
    let root = state(&canwu);
    assert_eq!(
        root.demands[&demand_id("middle")].status,
        DemandStatus::Expired
    );
    assert_eq!(
        root.demands[&demand_id("partial")].status,
        DemandStatus::PartiallyFulfilled
    );
    assert_eq!(pending_wakes(&canwu), vec![expiry()]);

    canwu
        .settle_boundary(BoundaryRequest::at(expiry()))
        .expect("the wake's boundary settles");
    assert_partial_expired(&state(&canwu));
    assert!(pending_wakes(&canwu).is_empty());
}

/// Stored archive objects by namespace and object id.
type ArchiveObjects = BTreeMap<(String, String), Vec<u8>>;

#[derive(Clone, Default)]
struct MemoryArchive {
    objects: Arc<RwLock<ArchiveObjects>>,
}

impl ResourceArchiveStore for MemoryArchive {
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
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        Ok(())
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        Ok(())
    }
}

impl canwu_api::PluginArchiveObjectProvider for MemoryArchive {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }
}

/// How many demands the bulk runs install.
const BULK: usize = 300;

/// The instant every bulk demand expires at.
fn bulk_expiry() -> SimTime {
    minute(60)
}

fn bulk_id(index: usize) -> ResourceDemandId {
    demand_id(&format!("bulk-{index:03}"))
}

/// A run of `root` under `plugins`, with `archive` as its archive object
/// provider and the wake the host queues for the root's demands.
fn root_run(
    root: ResourceState,
    plugins: &[&dyn SimulationPlugin],
    archive: &MemoryArchive,
) -> Canwu {
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![EntityRef::Person(PersonId::new(CUSTODIAN))],
    )
    .with_domain_records(root.into_records().expect("the root persists"));
    let mut canwu = Canwu::new_with_plugins(300, scenario, plugins).expect("runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(archive.clone()));
    enqueue_resource_demand_expiry_wake(&mut canwu)
        .expect("the wake queues")
        .expect("the demands need a wake");
    canwu
}

/// A run of a root under `limits` holding [`BULK`] open demands that no
/// allocation pass ever reached, all expiring at [`bulk_expiry`], with the
/// wake the host queues for them.
fn bulk_run(
    limits: ResourceLimitsV1,
    plugins: &[&dyn SimulationPlugin],
    archive: &MemoryArchive,
) -> Canwu {
    let mut root = base(limits);
    for index in 0..BULK {
        let mut bulk = demand(&format!("bulk-{index:03}"), 1, bulk_expiry());
        bulk.source_policy = ResourceDemandSourcePolicyV1::ExactAccounts(vec![account("left")]);
        root.install_demand(bulk).expect("bulk demand");
    }
    root_run(root, plugins, archive)
}

/// How many bulk demands read `Expired`.
fn bulk_expired(canwu: &Canwu) -> usize {
    let root = state(canwu);
    (0..BULK)
        .filter(|index| root.demands[&bulk_id(*index)].status == DemandStatus::Expired)
        .count()
}

/// Installs an opening account `name` of the custodian holding `balance`.
fn install_account(root: &mut ResourceState, name: &str, balance: u64) {
    root.install_opening_account(ResourceAccount {
        id: account(name),
        revision: ResourceRevision::INITIAL,
        custodian: holder(),
        resource_revision: resource(),
        unit_revision: unit(),
        balance,
        capacity: None,
        protected_floor_policy: None,
        closed: false,
        place_scope: None,
    })
    .expect("account");
}

/// A root under `limits` whose head demand `head` holds one reservation of
/// one unit on each of `reservations` accounts of its own, from a
/// submission and an allocation pass whose two outcomes are hot terminal
/// records, and behind it the one-record demands `smalls` on the left
/// account; all expire at [`bulk_expiry`].
fn head_of_line_root(
    limits: ResourceLimitsV1,
    head: &str,
    reservations: usize,
    smalls: &[&str],
) -> ResourceState {
    let mut root = base(limits);
    let accounts = (0..reservations)
        .map(|index| format!("{head}-{index}"))
        .collect::<Vec<_>>();
    for name in &accounts {
        install_account(&mut root, name, 1);
    }
    let mut demand_at_head = demand(
        head,
        u64::try_from(reservations).expect("count"),
        bulk_expiry(),
    );
    demand_at_head.source_policy = ResourceDemandSourcePolicyV1::ExactAccounts(
        accounts.iter().map(|name| account(name)).collect(),
    );
    applied(
        &mut root,
        &ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
            operation_key: key(&format!("fixture:submit:{head}")),
            demand: demand_at_head,
        }),
    );
    let revision = root.state_revision;
    applied(
        &mut root,
        &ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key(&format!("fixture:allocate:{head}")),
            expected_state_revision: revision,
            at: SimTime::EPOCH,
            candidate_limit: 4,
        }),
    );
    assert_eq!(
        root.reservation_by_demand[&demand_id(head)].len(),
        reservations
    );
    assert_eq!(root.hot_terminal_records(), 2, "the two setup outcomes");
    for name in smalls {
        let mut small = demand(name, 1, bulk_expiry());
        small.source_policy = ResourceDemandSourcePolicyV1::ExactAccounts(vec![account("left")]);
        root.install_demand(small).expect("small demand");
    }
    // The head is the first due demand the sweep reaches.
    assert_eq!(
        root.demand_expiry_index[&bulk_expiry()].first(),
        Some(&demand_id(head))
    );
    root.validate().expect("the root holds");
    root
}

/// The resource traces one boundary emitted.
struct Traces {
    skips: Vec<ResourceIngressSkipV1>,
    deferrals: Vec<ResourceDemandExpiryDeferredV1>,
}

/// Settles one boundary at `at` and returns the resource traces it emitted.
fn settle_traces(canwu: &mut Canwu, at: SimTime) -> Traces {
    let events = canwu.events().len();
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .expect("a sweep never fails its boundary");
    let emitted = &canwu.events()[events..];
    Traces {
        skips: emitted
            .iter()
            .filter_map(ResourceIngressSkipV1::from_event)
            .collect(),
        deferrals: emitted
            .iter()
            .filter_map(ResourceDemandExpiryDeferredV1::from_event)
            .collect(),
    }
}

/// CM Design's bulk test, and the review's no-room path: 300 never-allocated
/// demands expire at one instant under the canonical limits, whose archive
/// room holds 256 closures. The wake's boundary expires the 256 that fit and
/// emits one deferral for the other 44, which read open past their instant;
/// nothing is retried on a timer. A loaded run queues no wake for them. A
/// later boundary that sweeps without room, whether it carries only another
/// plugin's packet or a wake the host queued, expires nothing and emits the
/// same deferral; the boundary of the archive commit that makes room expires
/// the 44. Progress is bounded in archive commits, not boundaries. No packet
/// is reported skipped at any point.
#[test]
fn three_hundred_demands_at_one_instant_expire_by_the_archive_commit_that_makes_room() {
    let plugin = ResourcePlugin::default();
    let archive = MemoryArchive::default();
    let limits = ResourceLimitsV1::canonical();
    assert_eq!(limits.max_archive_candidates, 256);
    let tick_plugin = TickPlugin;
    let plugins: [&dyn SimulationPlugin; 2] = [&tick_plugin, &plugin];
    let mut canwu = bulk_run(limits, &plugins, &archive);
    assert_eq!(pending_wakes(&canwu), vec![bulk_expiry()]);

    let traces = settle_traces(&mut canwu, bulk_expiry());
    assert_eq!(bulk_expired(&canwu), 256, "what the room holds expires");
    for index in 0..256 {
        assert_eq!(
            state(&canwu).demands[&bulk_id(index)].status,
            DemandStatus::Expired,
            "the sweep keeps expiry order"
        );
    }
    assert!(traces.skips.is_empty());
    assert_eq!(
        traces.deferrals,
        vec![ResourceDemandExpiryDeferredV1 {
            at: bulk_expiry(),
            due: 44,
            reason: ResourceIngressSkipReasonV1::ArchiveBacklog,
            budget: 2_048,
        }]
    );
    assert!(pending_wakes(&canwu).is_empty(), "no timed retry");

    // A run loaded mid-backlog, and the run itself, need no wake: the
    // demands left are past their instant for want of room.
    let (checkpoint, hash) = canwu
        .continuation_checkpoint()
        .expect("the continuation checkpoint builds");
    let mut restored =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
            .expect("the run restores");
    assert!(
        enqueue_resource_demand_expiry_wake(&mut restored)
            .expect("the helper reads the restored run")
            .is_none()
    );
    assert!(pending_wakes(&restored).is_empty());
    assert!(
        enqueue_resource_demand_expiry_wake(&mut canwu)
            .expect("the helper reads the run")
            .is_none()
    );

    // A boundary with no resource packet, only another plugin's tick,
    // sweeps without room: it expires nothing and traces it.
    tick(&mut canwu, minute(61));
    let traces = settle_traces(&mut canwu, minute(61));
    assert_eq!(bulk_expired(&canwu), 256);
    assert!(traces.skips.is_empty());
    assert_eq!(traces.deferrals.len(), 1);
    assert_eq!(traces.deferrals[0].at, minute(61));
    assert_eq!(traces.deferrals[0].due, 44);
    assert_eq!(
        traces.deferrals[0].reason,
        ResourceIngressSkipReasonV1::ArchiveBacklog
    );

    // So does one that admits a wake the host queued.
    canwu
        .enqueue_plugin_ingress(PluginIngressRequest::new(
            PLUGIN_NAME,
            RESOURCE_DEMAND_EXPIRY_WAKE_INGRESS,
            minute(62),
            serde_json::json!({ "format_version": 1 }),
        ))
        .expect("a wake queues");
    let traces = settle_traces(&mut canwu, minute(62));
    assert_eq!(bulk_expired(&canwu), 256);
    assert!(traces.skips.is_empty());
    assert_eq!(traces.deferrals.len(), 1);
    assert_eq!(traces.deferrals[0].at, minute(62));
    assert_eq!(traces.deferrals[0].due, 44);
    assert!(pending_wakes(&canwu).is_empty(), "no timed retry");

    // One archive commit makes room for the rest, in its own boundary.
    let hot = state(&canwu);
    let prepared = hot
        .prepare_resource_archive(hot.terminal_archive_candidates.len(), &archive)
        .expect("prepare archive commit");
    enqueue_resource_archive(&mut canwu, &prepared, &archive).expect("enqueue archive commit");
    let traces = settle_traces(&mut canwu, minute(62));
    assert!(traces.skips.is_empty(), "the commit applied");
    assert!(traces.deferrals.is_empty());
    // The commit took the 256 expired closures out of the root, and the
    // other 44 expired in its boundary.
    let root = state(&canwu);
    assert!(
        (0..256).all(|index| !root.demands.contains_key(&bulk_id(index))),
        "the commit archived the expired closures"
    );
    assert!(
        (256..BULK).all(|index| root.demands[&bulk_id(index)].status == DemandStatus::Expired),
        "the rest expire once the commit makes room"
    );
    assert!(state(&canwu).demand_expiry_index.is_empty());
    assert!(pending_wakes(&canwu).is_empty());
}

/// Under a budget of 128 expiries a sweep, with room for every closure, the
/// wake's boundary expires 256 (one sweep before its packets and one after)
/// and wakes the next boundary at the same instant, which expires the
/// other 44.
#[test]
fn demands_past_the_sweep_budget_expire_in_the_next_boundary_at_the_instant() {
    let plugin = ResourcePlugin::default();
    let archive = MemoryArchive::default();
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_allocation_candidates = 128;
    limits.max_archive_candidates = 1_024;
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let mut canwu = bulk_run(limits, &plugins, &archive);

    let traces = settle_traces(&mut canwu, bulk_expiry());
    assert!(traces.skips.is_empty() && traces.deferrals.is_empty());
    assert_eq!(bulk_expired(&canwu), 256);
    assert_eq!(pending_wakes(&canwu), vec![bulk_expiry()]);
    let traces = settle_traces(&mut canwu, bulk_expiry());
    assert!(traces.skips.is_empty() && traces.deferrals.is_empty());
    assert_eq!(bulk_expired(&canwu), BULK);
    assert!(pending_wakes(&canwu).is_empty());
}

/// The review's never-fitting case: room for 9 hot terminal records, two of
/// them taken by the setup's outcomes, and a budget of 4 expiries a sweep.
/// The first demand due holds 4 reservations, so its closure of 9 records
/// can never fit beside the backlog (9 + 1 > 9). Seven one-record demands
/// behind it at the same instant all expire in the wake's boundary, four in
/// the sweep before its packets and three after, filling the 7 free slots:
/// the big one is passed over in each sweep without counting against the
/// budget (counted, the sweeps would expire three each and leave one). It
/// stays open, the deferral names a permanent shortage, and no wake is left.
#[test]
fn a_closure_that_never_fits_does_not_hold_back_the_demands_behind_it() {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 9;
    limits.max_allocation_candidates = 4;
    let smalls = [
        "small-1", "small-2", "small-3", "small-4", "small-5", "small-6", "small-7",
    ];
    let root = head_of_line_root(limits, "big", 4, &smalls);
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let archive = MemoryArchive::default();
    let mut canwu = root_run(root, &plugins, &archive);

    let traces = settle_traces(&mut canwu, bulk_expiry());
    let root = state(&canwu);
    for name in smalls {
        assert_eq!(
            root.demands[&demand_id(name)].status,
            DemandStatus::Expired,
            "{name} expires behind the big closure"
        );
    }
    assert_ne!(
        root.demands[&demand_id("big")].status,
        DemandStatus::Expired
    );
    assert!(root.demand_expiry_index[&bulk_expiry()].contains(&demand_id("big")));
    assert!(traces.skips.is_empty());
    assert_eq!(traces.deferrals.len(), 1);
    assert_eq!(traces.deferrals[0].due, 1);
    assert_eq!(
        traces.deferrals[0].reason,
        ResourceIngressSkipReasonV1::ReservedCapacity
    );
    assert!(pending_wakes(&canwu).is_empty(), "no retry is left for it");
}

/// The review's head-of-line case (R19, with R27's order): room for 8 hot
/// terminal records, two of them taken by the setup's outcomes, and a
/// budget of 6. The first demand due, `head` (it sorts before `small-*`,
/// which the root asserts), holds 3 reservations, a closure of 7 records: more than the 6 free,
/// but it fits once an archive commit empties the backlog (7 + 1 <= 8). The
/// four one-record demands behind it expire at the instant; the head stays
/// open with an archive-backlog deferral and no wake, and expires in the
/// boundary of the archive commit.
#[test]
fn a_closure_larger_than_the_free_room_waits_without_holding_back_smaller_ones() {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 8;
    limits.max_allocation_candidates = 6;
    let smalls = ["small-1", "small-2", "small-3", "small-4"];
    let root = head_of_line_root(limits, "head", 3, &smalls);
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let archive = MemoryArchive::default();
    let mut canwu = root_run(root, &plugins, &archive);

    let traces = settle_traces(&mut canwu, bulk_expiry());
    let root = state(&canwu);
    for name in smalls {
        assert_eq!(
            root.demands[&demand_id(name)].status,
            DemandStatus::Expired,
            "{name} expires behind the head's closure"
        );
    }
    assert_ne!(
        root.demands[&demand_id("head")].status,
        DemandStatus::Expired
    );
    assert!(traces.skips.is_empty());
    assert_eq!(traces.deferrals.len(), 1);
    assert_eq!(traces.deferrals[0].due, 1);
    assert_eq!(
        traces.deferrals[0].reason,
        ResourceIngressSkipReasonV1::ArchiveBacklog
    );
    assert!(pending_wakes(&canwu).is_empty());

    // The archive commit's boundary makes room, and the head expires there.
    let hot = state(&canwu);
    let prepared = hot
        .prepare_resource_archive(hot.terminal_archive_candidates.len(), &archive)
        .expect("prepare archive commit");
    enqueue_resource_archive(&mut canwu, &prepared, &archive).expect("enqueue archive commit");
    let traces = settle_traces(&mut canwu, bulk_expiry());
    assert!(traces.skips.is_empty() && traces.deferrals.is_empty());
    assert_eq!(
        state(&canwu).demands[&demand_id("head")].status,
        DemandStatus::Expired
    );
    assert!(pending_wakes(&canwu).is_empty());
}

/// The encoded size of `root`, the size `max_state_bytes` bounds: the
/// least cap under which [`ResourceState::validate`] passes.
fn encoded_bytes(root: &ResourceState) -> usize {
    let fits = |bytes: usize| {
        let mut probe = root.clone();
        probe.limits.max_state_bytes = bytes;
        probe.validate().is_ok()
    };
    let mut high = serde_json::to_vec(root).expect("root bytes").len() * 4;
    assert!(fits(high), "the root fits four times its inline size");
    let mut low = 0;
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if fits(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// Six demands of one unit, each allocated on an account of its own, due at
/// [`bulk_expiry`], under `limits`.
fn capped_root(limits: ResourceLimitsV1) -> ResourceState {
    let mut root = base(limits);
    for index in 0..6 {
        let name = format!("capped-{index}");
        install_account(&mut root, &name, 1);
        let mut capped = demand(&name, 1, bulk_expiry());
        capped.source_policy = ResourceDemandSourcePolicyV1::ExactAccounts(vec![account(&name)]);
        root.install_demand(capped).expect("capped demand");
    }
    let revision = root.state_revision;
    applied(
        &mut root,
        &ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key("fixture:allocate:capped"),
            expected_state_revision: revision,
            at: SimTime::EPOCH,
            candidate_limit: 6,
        }),
    );
    root
}

/// The review's byte-cap path (R17, recalibrated for R26): six allocated
/// demands on six accounts of their own are due, with archive room for
/// every closure. A probe run at the canonical cap measures the encoded
/// root before the sweep (`before`) and with all six expired (`after`). The
/// operation share of the cap is set two thirds of the way between them, so
/// the six expiries do not fit and one does. The sweep attaches every chosen
/// closure before its one copy, halves its expiries until they fit (three or
/// one), and the boundary persists that partial keep: those demands read
/// `Expired` in the persisted root with their reservations expired, the
/// rest stay open with theirs, and one `root_limit` deferral counts them.
#[test]
fn a_sweep_past_the_byte_cap_keeps_the_expiries_that_fit() {
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let archive = MemoryArchive::default();
    let before = encoded_bytes(&capped_root(ResourceLimitsV1::canonical()));
    let mut probe = root_run(
        capped_root(ResourceLimitsV1::canonical()),
        &plugins,
        &archive,
    );
    probe
        .settle_boundary(BoundaryRequest::at(bulk_expiry()))
        .expect("the probe settles");
    let expired = state(&probe);
    assert!(
        expired
            .demands
            .values()
            .all(|demand| demand.status == DemandStatus::Expired),
        "the canonical cap takes all six"
    );
    let after = encoded_bytes(&expired);
    assert!(after > before);
    let target = before + (after - before) * 2 / 3;
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_state_bytes = target;
    while limits.operation_state_bytes() < target {
        limits.max_state_bytes += 1;
    }
    let root = capped_root(limits);
    root.validate().expect("the root fits its cap");
    assert!(encoded_bytes(&root) < root.limits.operation_state_bytes());
    let mut canwu = root_run(root, &plugins, &archive);

    let traces = settle_traces(&mut canwu, bulk_expiry());
    let root = state(&canwu);
    let mut kept = 0;
    for index in 0..6 {
        let capped = &root.demands[&demand_id(&format!("capped-{index}"))];
        let reservations = &root.reservation_by_demand[&capped.id];
        assert_eq!(reservations.len(), 1, "its reservation is kept");
        let reservation = &root.reservations[reservations.first().expect("reservation")];
        if capped.status == DemandStatus::Expired {
            kept += 1;
            assert_eq!(reservation.status, ReservationStatus::Expired);
        } else {
            assert_eq!(reservation.status, ReservationStatus::Active);
        }
    }
    assert!(
        (1..6).contains(&kept),
        "a partial keep persists, not {kept} of 6"
    );
    assert!(traces.skips.is_empty());
    assert_eq!(traces.deferrals.len(), 1);
    assert_eq!(
        traces.deferrals[0].due,
        6 - u64::try_from(kept).expect("count")
    );
    assert_eq!(
        traces.deferrals[0].reason,
        ResourceIngressSkipReasonV1::RootLimit
    );
    assert!(pending_wakes(&canwu).is_empty());
}

/// Starts a transfer to a new account `dest` on the right leg of the demand
/// `partial`, under the root's first single-step lease (no reacquire
/// cooldown applies), and returns the transfer. Nothing has drawn on the
/// demand, so its revision is still the one its legs recorded.
fn begin_right_transfer(root: &mut ResourceState) -> ResourceTransferId {
    install_account(root, "dest", 0);
    let leg = root
        .allocation_legs
        .values()
        .find(|leg| leg.account == account("right"))
        .cloned()
        .expect("right leg");
    let account_revision = root.accounts[&leg.account].revision;
    assert_eq!(root.demands[&leg.demand].revision, leg.demand_revision);
    let demand_revision = leg.demand_revision;
    let start_key = key("fixture:start:right");
    let acquisition =
        CompletionLeaseAcquisitionId::new("fixture:lease:right").expect("acquisition");
    applied(
        root,
        &ResourceOperationRequestV1::Completion(ResourceCompletionOperationV1::SingleStepLease(
            SingleStepCompletionLeaseV1 {
                lease: RequestCompletionLeaseV1 {
                    id: acquisition.clone(),
                    operation_key: start_key.clone(),
                    holder: holder(),
                    operation_namespace: NAMESPACE.to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope: EligibilityEnvelopeV1::new(
                        Vec::new(),
                        BTreeMap::new(),
                        BTreeSet::new(),
                        Vec::new(),
                        Vec::new(),
                    )
                    .expect("envelope"),
                    recipe: CompletionCapacityRecipeV1 {
                        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
                        mutations: 2,
                        reports_per_holder: 0,
                        holders: 0,
                        bytes: 1_024,
                    },
                    expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                },
                grant_id: CompletionCapacityGrantId::new("fixture:grant:right").expect("grant"),
                target_versions: vec![
                    CompletionLockedTargetV1::Account {
                        id: leg.account.clone(),
                        revision: account_revision,
                    },
                    CompletionLockedTargetV1::AllocationLeg {
                        id: leg.id.clone(),
                        revision: leg.revision,
                    },
                    CompletionLockedTargetV1::Demand {
                        id: leg.demand.clone(),
                        revision: demand_revision,
                    },
                ],
                current_boundary: 1,
            },
        )),
    );
    let certificate = root.completion_leases.certificates[&acquisition].clone();
    let transfer = ResourceTransferId::new("fixture:transfer:right").expect("transfer");
    applied(
        root,
        &ResourceOperationRequestV1::BeginTransfer(ResourceTransferStartRequestV1 {
            operation_key: start_key,
            transfer_id: transfer.clone(),
            allocation: (&leg).into(),
            expected_account_revision: account_revision,
            destination: Some(account("dest")),
            at: SimTime::EPOCH,
            completion_certificate: certificate,
        }),
    );
    transfer
}

/// The review's held-closure case (R20, rebuilt for R25): the demand
/// `partial` of 100 holds 40 reserved on the left account and 60 on the
/// right, and an open transfer draws on the right leg, so the closure is
/// held and its expiry adds no hot record. The archive room is full. The
/// demand still expires at its instant: its left reservation and leg expire
/// and the left account's 40 return, the transfer stays open, and a
/// one-record demand due at the same instant waits for room.
#[test]
fn a_demand_whose_closure_an_open_transfer_holds_expires_while_the_room_is_full() {
    let mut root = base(ResourceLimitsV1::canonical());
    applied(
        &mut root,
        &ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
            operation_key: key("fixture:submit:partial"),
            demand: demand("partial", 100, expiry()),
        }),
    );
    let revision = root.state_revision;
    applied(
        &mut root,
        &ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key("fixture:allocate:partial"),
            expected_state_revision: revision,
            at: SimTime::EPOCH,
            candidate_limit: 4,
        }),
    );
    let transfer = begin_right_transfer(&mut root);
    assert!(root.active_transfers.contains(&transfer));
    let left = root
        .reservations
        .values()
        .find(|reservation| reservation.account == account("left"))
        .cloned()
        .expect("left reservation");
    assert_eq!(
        left.status,
        ReservationStatus::Active,
        "the other leg is active"
    );
    assert_eq!(
        root.account_quantities(&account("left"))
            .expect("left")
            .reserved,
        40
    );
    let mut waiting = demand("waiting", 1, expiry());
    waiting.source_policy = ResourceDemandSourcePolicyV1::ExactAccounts(vec![account("left")]);
    root.install_demand(waiting).expect("waiting demand");
    // No archive room is free.
    root.limits.max_archive_candidates = root.hot_terminal_records();
    root.validate().expect("the full root holds");
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let archive = MemoryArchive::default();
    let mut canwu = root_run(root, &plugins, &archive);

    let traces = settle_traces(&mut canwu, expiry());
    let root = state(&canwu);
    let partial = &root.demands[&demand_id("partial")];
    assert_eq!(partial.status, DemandStatus::Expired);
    assert_eq!(partial.fulfilled, 0, "the transfer has not settled");
    assert_eq!(
        root.reservations[&left.id].status,
        ReservationStatus::Expired
    );
    assert_eq!(
        root.allocation_legs[&left.allocation_leg].status,
        AllocationLegStatus::Expired
    );
    assert_eq!(
        root.account_quantities(&account("left"))
            .expect("left")
            .reserved,
        0,
        "the left account's 40 return"
    );
    assert!(
        root.active_transfers.contains(&transfer),
        "the transfer is open"
    );
    assert_ne!(
        root.demands[&demand_id("waiting")].status,
        DemandStatus::Expired
    );
    assert!(traces.skips.is_empty());
    assert_eq!(traces.deferrals.len(), 1);
    assert_eq!(traces.deferrals[0].due, 1);
    assert!(pending_wakes(&canwu).is_empty());
}

/// The helper's fresh-run branch (R23): a run that starts at minute 100
/// with an opening demand that expired at 60 gets one wake at 100, a second
/// call queues nothing, the boundary at 100 expires the demand and leaves no
/// wake, and the helper then queues nothing.
#[test]
fn a_fresh_run_with_an_overdue_opening_demand_gets_one_wake_at_its_time() {
    let mut root = base(ResourceLimitsV1::canonical());
    root.install_demand(demand("late", 1, minute(60)))
        .expect("late demand");
    let scenario = Scenario::new(
        minute(100),
        vec![EntityRef::Person(PersonId::new(CUSTODIAN))],
    )
    .with_domain_records(root.into_records().expect("the root persists"));
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let mut canwu = Canwu::new_with_plugins(123, scenario, &plugins).expect("runtime");

    let receipt = enqueue_resource_demand_expiry_wake(&mut canwu)
        .expect("the wake queues")
        .expect("the overdue demand needs a wake");
    assert_eq!(receipt.due_at, minute(100));
    assert!(
        enqueue_resource_demand_expiry_wake(&mut canwu)
            .expect("the wake is pending")
            .is_none()
    );
    assert_eq!(pending_wakes(&canwu), vec![minute(100)]);

    canwu
        .settle_boundary(BoundaryRequest::at(minute(100)))
        .expect("the wake's boundary settles");
    assert_eq!(
        state(&canwu).demands[&demand_id("late")].status,
        DemandStatus::Expired
    );
    assert!(pending_wakes(&canwu).is_empty());
    assert!(
        enqueue_resource_demand_expiry_wake(&mut canwu)
            .expect("the helper reads the run")
            .is_none()
    );
}
