//! Public integration contract for an installed, non-reference resource consumer.
#![allow(clippy::too_many_lines)]
use canwu_api::{
    BoundaryContext, BoundaryDirective, BoundaryPhase, BoundaryProposal, BoundaryRequest,
    BoundarySystemContract, Canwu, CanwuError, DomainRecord, DomainRecordClass, DomainRecordDraft,
    DomainRecordKind, DomainRecordLifecycle, DomainRecordMutation, DomainRecordSchema,
    DomainRecordType, DomainRecordVersionRef, DomainValueKindClass, EntityRef, KnowledgeHolderRef,
    PayloadSchema, PersonId, PluginRegistrar, Scenario, SimDuration, SimTime, SimulationPlugin,
    SimulationView, StateVisibility, SystemCadence, TypedDomainRecordRef,
};
use canwu_resource::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const CONSUMER: &str = "fixture-consumer";
fn digest(value: char) -> String {
    value.to_string().repeat(64)
}
fn holder(value: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(value))
}
fn budget() -> RunBudgetRevisionV1 {
    RunBudgetRevisionV1 {
        revision: ResourceRevision::INITIAL,
        total_completion_units: 1_000_000,
        shared_pending_slots: 4,
        partitions: vec![1, 2]
            .into_iter()
            .map(|id| CompletionCapacityPartitionV1 {
                authority: holder(id),
                operation_namespace: "test.resource".to_owned(),
                guaranteed_units: 400_000,
                reserved_pending_slots: 4,
                maximum_burst_units: 100_000,
                request_token_capacity: 4,
                request_token_refill_minutes: 1,
                reacquire_cooldown_minutes: 1,
                root_acquisition_cap_per_sim_time: 4,
                guaranteed_max_wait_boundaries: 4,
            })
            .collect(),
        semantic_digest: String::new(),
    }
    .seal()
    .expect("budget")
}

struct Fixture {
    state: ResourceState,

    resource: ResourceDefinitionRevisionId,
    unit: ResourceUnitRevisionId,
    floor: ProtectedFloorPolicyRevisionId,
}

fn fixture(balance: u64, floor: u64) -> Fixture {
    let mut state = ResourceState::empty(ResourceLimitsV1::canonical()).expect("empty state");
    state.install_run_budget(budget()).expect("budget");
    let unit = ResourceUnitRevisionId::new("test:unit:kg:v1").expect("unit");
    state
        .install_unit(ResourceUnitRevision {
            id: unit.clone(),
            revision: ResourceRevision::INITIAL,
            symbol: "kg".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: digest('0'),
        })
        .expect("unit");
    let resource = ResourceDefinitionRevisionId::new("test:resource:grain:v1").expect("resource");
    let scope = ResourceScopeId::new("test:scope:local").expect("scope");
    state
        .install_definition(ResourceDefinitionRevision {
            id: resource.clone(),
            resource: ResourceDefinitionId::new("test:resource:grain").expect("definition"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: unit.clone(),
            quality: ResourceQualityId::new("test:quality:merchantable").expect("quality"),
            scope: scope.clone(),
            effective_from: SimTime::EPOCH,
            effective_until: None,
            process_suitability: BTreeSet::new(),
            semantic_digest: digest('1'),
        })
        .expect("definition");
    let floor_id = ProtectedFloorPolicyRevisionId::new("test:floor:seed:v1").expect("floor");
    state
        .install_protected_floor_policy(ProtectedFloorPolicyRevision {
            id: floor_id.clone(),
            revision: ResourceRevision::INITIAL,
            floor,
            override_classes: BTreeSet::from(["emergency".to_owned()]),
            semantic_digest: digest('2'),
        })
        .expect("floor policy");
    let account = ResourceAccountId::new("test:account:source").expect("account");
    let destination = ResourceAccountId::new("test:account:destination").expect("destination");
    for (id, custodian, opening) in [
        (account.clone(), holder(1), balance),
        (destination.clone(), holder(2), 0),
    ] {
        state
            .install_opening_account(ResourceAccount {
                id,
                revision: ResourceRevision::INITIAL,
                custodian,
                resource_revision: resource.clone(),
                unit_revision: unit.clone(),
                balance: opening,
                capacity: Some(1_000),
                protected_floor_policy: Some(floor_id.clone()),
                closed: false,
                place_scope: None,
            })
            .expect("account");
    }
    Fixture {
        state,

        resource,
        unit,
        floor: floor_id,
    }
}

struct ConsumerRecord;
impl DomainRecordType for ConsumerRecord {
    type Payload = Value;
    type Class = DomainValueKindClass;
    const NAMESPACE: &'static str = "fixture.consumer";
    const NAME: &'static str = "authorization";
}
fn consumer_ref() -> TypedDomainRecordRef<ConsumerRecord> {
    TypedDomainRecordRef::new("consumer")
}
struct ConsumerPlugin;
impl SimulationPlugin for ConsumerPlugin {
    fn name(&self) -> &'static str {
        CONSUMER
    }
    fn version(&self) -> &'static str {
        "1"
    }
    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000c1"
    }
    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::for_record::<ConsumerRecord>();
        schema.payload_schema = PayloadSchema::Any;
        let own = schema.state_key();
        registrar.register_record_schema(schema)?;
        let mut contract = BoundarySystemContract::new(
            "publish-consumption-intent",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        contract.reads = vec![
            own.clone(),
            DomainRecordSchema::for_record::<ResourceRuntimeRecord>().state_key(),
            resource_hot_terminal_state_key(),
        ];
        contract.writes = vec![own];
        contract.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(contract, publish_intent)
    }
}

// The fixture provider owns its authorization record and publishes through a
// canonical boundary mutation. Fault modes model a buggy provider; ResourcePlugin
// must still reject invalid typed authorization without changing conserved state.
fn publish_intent(
    view: &SimulationView<'_>,
    _: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let own = view
        .domain_record(&consumer_ref().into_untyped())?
        .expect("consumer record");
    if own.payload["published"] == true {
        return Ok(BoundaryProposal::default());
    }
    // The live root: the allocated leg is live, not hot terminal. Its
    // account is a live record of its own bucket, read by identity.
    let mut reader = ResourceRootReader::load(view)?.expect("resource record");
    let account = reader
        .state()
        .allocation_legs
        .values()
        .next()
        .expect("allocated demand")
        .account
        .clone();
    reader.attach_live([ResourceLiveRecordKeyV1::Account(account)])?;
    let resource = reader.into_state();
    let leg = resource
        .allocation_legs
        .values()
        .next()
        .expect("allocated demand");
    let mut intent = ResourceConsumptionIntentV1 {
        id: ResourceConsumptionIntentId::new("fixture:intent").expect("id"),
        provider_plugin: CONSUMER.to_owned(),
        demand: leg.demand.clone(),
        demand_revision: leg.demand_revision,
        allocation: leg.into(),
        account: leg.account.clone(),
        expected_account_revision: resource.accounts[&leg.account].revision,
        consumption_id: ResourceConsumptionId::new("fixture:consumption").expect("id"),
        operation_key: ResourceOperationKey::new("fixture:consume").expect("id"),
        quantity: leg.quantity,
        status: ResourceConsumptionIntentStatusV1::Authorized,
        semantic_digest: String::new(),
    }
    .seal()
    .expect("valid provider intent");
    let fault = own.payload["fault"].as_str().expect("fixture fault");
    match fault {
        "retired" => {
            intent.status = ResourceConsumptionIntentStatusV1::Retired;
            intent = intent.seal().expect("retired intent");
        }
        "digest" => intent.semantic_digest = digest('f'),
        "wrong-demand" => {
            intent.demand = ResourceDemandId::new("fixture:other-demand").expect("id");
            intent = intent.seal().expect("different demand");
        }
        _ => {}
    }
    let mut intents = BTreeMap::from([(intent.id.to_string(), intent.clone())]);
    if fault == "ambiguous" || fault == "oversized" {
        let count = if fault == "ambiguous" {
            2
        } else {
            resource.limits.max_operation_outcomes + 1
        };
        for index in 1..count {
            let mut other = intent.clone();
            other.id =
                ResourceConsumptionIntentId::new(format!("fixture:intent:{index}")).expect("id");
            other = other.seal().expect("second intent");
            intents.insert(other.id.to_string(), other);
        }
    }
    let payload = if fault == "missing" {
        json!({"published": true, "pending_consumption": intent})
    } else {
        json!({"published": true, "resource_consumption_intents": intents})
    };
    let record = DomainRecordDraft::from_typed(consumer_ref(), &payload)?;
    Ok(BoundaryProposal {
        directives: vec![BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Update {
                record,
                expected_version: own.version,
            },
            summary: "Consumer publishes its exact resource authorization".to_owned(),
        }],
        ..BoundaryProposal::default()
    })
}

fn read_resources(simulation: &Canwu) -> ResourceState {
    resource_state(simulation)
        .expect("resource query")
        .expect("resources")
        .1
}
fn settle(simulation: &mut Canwu) {
    settle_at(simulation, SimTime::EPOCH);
}
fn settle_at(simulation: &mut Canwu, at: SimTime) {
    simulation
        .settle_boundary(BoundaryRequest::at(at))
        .expect("canonical boundary");
}
fn completion_at(simulation: &mut Canwu, at: SimTime, operation: &ResourceCompletionOperationV1) {
    enqueue_resource_completion_operation(simulation, at, operation).expect("lease ingress");
    settle_at(simulation, at);
}
fn resource_plugin() -> ResourcePlugin {
    ResourcePlugin::new([DomainRecordKind::for_type::<ConsumerRecord>()])
}

fn prepared(fault: &str) -> (Canwu, ResourceAdapterOperationV1, DomainRecordVersionRef) {
    prepared_expiring(
        fault,
        SimTime::EPOCH + SimDuration::days(10),
        SimTime::EPOCH,
    )
}

/// [`prepared`], with the demand expiring at `expires_at` and the provider's
/// allocation, authorization, lease, and consumption packet all at
/// `setup_at`: a completion lease is certified for its canonical boundary's
/// time, and a consumption redeems it only at that time.
fn prepared_expiring(
    fault: &str,
    expires_at: SimTime,
    setup_at: SimTime,
) -> (Canwu, ResourceAdapterOperationV1, DomainRecordVersionRef) {
    let mut initial = fixture(100, 0);
    // Genesis supplies opening inventory and a due demand, not authorization or a lease.
    initial.state.limits.max_operation_outcomes = 32;
    initial
        .state
        .install_demand(ResourceDemand {
            id: ResourceDemandId::new("fixture:demand").expect("id"),
            revision: ResourceRevision::INITIAL,
            requester: holder(1),
            source_policy: ResourceDemandSourcePolicyV1::default(),
            resource_revision: initial.resource.clone(),
            unit_revision: initial.unit.clone(),
            requested: 10,
            fulfilled: 0,
            minimum_useful: 10,
            partial_fulfillment: PartialFulfillmentPolicy::RejectPartial,
            alternative_group: None,
            due_at: SimTime::EPOCH,
            expires_at,
            priority: 10,
            tie_break: ResourceTieBreakKey::new("fixture:tie").expect("id"),
            admitted_sequence: 0,
            protected_floor_policy: Some(initial.floor.clone()),
            protection_override_class: None,
            status: DemandStatus::Open,
            rejection_reason: None,
        })
        .expect("demand");
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(1)),
            EntityRef::Person(PersonId::new(2)),
        ],
    )
    .with_domain_records(
        initial
            .state
            .into_records()
            .expect("genesis resources")
            .into_iter()
            .chain([DomainRecord {
                reference: consumer_ref().into_untyped(),
                owner: CONSUMER.to_owned(),
                class: DomainRecordClass::Record,
                version: 1,
                lifecycle: DomainRecordLifecycle::Active,
                payload: json!({"published": false, "fault": fault}),
                references: Vec::new(),
            }])
            .collect(),
    );
    let mut simulation =
        Canwu::new_with_plugins(31, scenario, &[&resource_plugin(), &ConsumerPlugin])
            .expect("installed consumer runtime");
    let original_source = simulation
        .current_domain_record_version(&consumer_ref().into_untyped())
        .expect("source query")
        .expect("initial source");
    let before = read_resources(&simulation);
    enqueue_resource_allocation(
        &mut simulation,
        setup_at,
        &holder(1),
        &ResourceAllocationRequestV1 {
            operation_key: ResourceOperationKey::new("fixture:allocate").expect("id"),
            expected_state_revision: before.state_revision,
            at: setup_at,
            candidate_limit: 32,
        },
    )
    .expect("allocation ingress");
    settle_at(&mut simulation, setup_at);
    simulation
        .settle_boundary(BoundaryRequest {
            at: setup_at,
            cadences: vec![SystemCadence::Daily],
        })
        .expect("provider publishes authorization");
    let source = simulation
        .current_domain_record_version(&consumer_ref().into_untyped())
        .expect("source query")
        .expect("published source");
    assert!(source.version > original_source.version);
    let state = read_resources(&simulation);
    let leg = state
        .allocation_legs
        .values()
        .next()
        .expect("live allocation")
        .clone();
    let operation_key = ResourceOperationKey::new("fixture:consume").expect("id");
    let acquisition = CompletionLeaseAcquisitionId::new("fixture:lease").expect("id");
    let envelope = EligibilityEnvelopeV1::new(
        vec![source.clone()],
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    completion_at(
        &mut simulation,
        setup_at,
        &ResourceCompletionOperationV1::Acquire(RequestCompletionLeaseV1 {
            id: acquisition.clone(),
            operation_key: operation_key.clone(),
            holder: holder(1),
            operation_namespace: "test.resource".to_owned(),
            eligibility_time: setup_at,
            eligibility_envelope: envelope.clone(),
            recipe: CompletionCapacityRecipeV1 {
                receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
                mutations: 2,
                reports_per_holder: 0,
                holders: 0,
                bytes: 2048,
            },
            expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned(), CONSUMER.to_owned()]),
            policy_class: CompletionPolicyClassV1::Guaranteed,
        }),
    );
    let resource_targets = vec![
        CompletionLockedTargetV1::Account {
            id: leg.account.clone(),
            revision: state.accounts[&leg.account].revision,
        },
        CompletionLockedTargetV1::AllocationLeg {
            id: leg.id.clone(),
            revision: leg.revision,
        },
        CompletionLockedTargetV1::Demand {
            id: leg.demand.clone(),
            revision: leg.demand_revision,
        },
    ];
    let resource_grant = CompletionCapacityGrantId::new("fixture:grant:resource").expect("id");
    let provider_grant = CompletionCapacityGrantId::new("fixture:grant:provider").expect("id");
    for (grant, owner, targets) in [
        (resource_grant.clone(), PLUGIN_NAME, resource_targets),
        (
            provider_grant.clone(),
            CONSUMER,
            vec![CompletionLockedTargetV1::ExternalRecord {
                version: source.clone(),
            }],
        ),
    ] {
        let state = read_resources(&simulation);
        completion_at(
            &mut simulation,
            setup_at,
            &ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: grant,
                acquisition: acquisition.clone(),
                expected_acquisition_revision: state.completion_leases.acquisitions[&acquisition]
                    .revision,
                owner_plugin: owner.to_owned(),
                target_versions: targets,
                current_boundary: 0,
            }),
        );
    }
    let state = read_resources(&simulation);
    let mut expected_acquisition_revision =
        state.completion_leases.acquisitions[&acquisition].revision;
    // Prepare both participants in one cut, then activate before lease expiry.
    for grant in [&resource_grant, &provider_grant] {
        enqueue_resource_completion_operation(
            &mut simulation,
            setup_at,
            &ResourceCompletionOperationV1::Prepare(PrepareCompletionCapacityV1 {
                acquisition: acquisition.clone(),
                expected_acquisition_revision,
                grant: grant.clone(),
                expected_grant_revision: state.completion_leases.grants[grant].revision,
                current_boundary: 0,
                eligibility_envelope_digest: envelope.digest.clone(),
            }),
        )
        .expect("prepare participant ingress");
        expected_acquisition_revision = expected_acquisition_revision.next().expect("revision");
    }
    settle_at(&mut simulation, setup_at);
    let state = read_resources(&simulation);
    completion_at(
        &mut simulation,
        setup_at,
        &ResourceCompletionOperationV1::Activate(ActivateCompletionLeaseV1 {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: state.completion_leases.acquisitions[&acquisition]
                .revision,
            grant: resource_grant.clone(),
            expected_grant_revision: state.completion_leases.grants[&resource_grant].revision,
            at: setup_at,
            current_boundary: 0,
            eligibility_envelope_digest: envelope.digest,
        }),
    );
    let state = read_resources(&simulation);
    let certificate = state
        .completion_leases
        .certificates
        .get(&acquisition)
        .unwrap_or_else(|| panic!("no certificate: {:?}", state.completion_leases))
        .clone();
    let packet = ResourceAdapterOperationV1 {
        provider_plugin: CONSUMER.to_owned(),
        provider_source: source.clone(),
        request: ResourceOperationRequestV1::Consume(ResourceConsumptionRequestV1 {
            operation_key,
            consumption_id: ResourceConsumptionId::new("fixture:consumption").expect("id"),
            allocation: (&leg).into(),
            expected_account_revision: state.accounts[&leg.account].revision,
            consumer_evidence: source,
            at: setup_at,
            completion_certificate: certificate,
        }),
    };
    (simulation, packet, original_source)
}

fn consume(simulation: &mut Canwu, packet: &ResourceAdapterOperationV1) {
    enqueue_resource_adapter_operation(simulation, SimTime::EPOCH, packet)
        .expect("consumer ingress");
    settle(simulation);
}

#[test]
fn installed_consumer_settles_once_and_survives_restore_and_exact_replay() {
    let (mut simulation, packet, _) = prepared("valid");
    let resource = resource_plugin();
    let plugins: [&dyn SimulationPlugin; 2] = [&resource, &ConsumerPlugin];
    let snapshot = simulation.snapshot_json().expect("prepared snapshot");
    let mut restored =
        from_resource_snapshot_json(&snapshot, &plugins).expect("restore prepared lease");
    consume(&mut simulation, &packet);
    consume(&mut restored, &packet);
    let after = read_resources(&simulation);
    let account = ResourceAccountId::new("test:account:source").expect("id");
    assert_eq!(after.accounts[&account].balance, 90);
    assert_eq!(after.consumptions.len(), 1);
    assert_eq!(after.conservation.admitted_consumption, 10);
    after.validate().expect("conservation and lease invariants");
    assert_eq!(after, read_resources(&restored));
    assert_eq!(
        simulation.boundary_head_hash(),
        restored.boundary_head_hash()
    );
    let replayed =
        replay_resource_from_journal(&plugins, &simulation.replay_journal()).expect("exact replay");
    assert_eq!(
        simulation.snapshot_json().expect("snapshot"),
        replayed.snapshot_json().expect("replay snapshot")
    );
    let terminal = from_resource_snapshot_json(
        &simulation.snapshot_json().expect("terminal snapshot"),
        &plugins,
    )
    .expect("terminal restore");
    assert_eq!(after, read_resources(&terminal));
    assert!(
        from_resource_snapshot_json(&snapshot, &[&ResourcePlugin::default(), &ConsumerPlugin])
            .is_err()
    );
    assert!(from_resource_snapshot_json(&snapshot, &[&resource]).is_err());
    // A canonical adapter retry of the settled request is answered by its own
    // outcome: no second debit, no event, and its boundary commits.
    enqueue_resource_adapter_operation(&mut simulation, SimTime::EPOCH, &packet)
        .expect("duplicate ingress");
    simulation
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("a resend settles nothing without failing its boundary");
    assert_eq!(after, read_resources(&simulation));
    assert!(
        !simulation
            .events()
            .iter()
            .any(|event| ResourceIngressSkipV1::from_event(event).is_some())
    );
}

/// Gap G-142 (a) for a consumption: the second copy of an adapter packet in
/// the same boundary must take back the outcome the first copy recorded and
/// moved aside. A missed take-back settles it again on the live root, which
/// the debug whole-root comparison refuses.
#[test]
fn an_adapter_packet_sent_twice_in_one_boundary_debits_once() {
    let (mut simulation, packet, _) = prepared("valid");
    for _ in 0..2 {
        enqueue_resource_adapter_operation(&mut simulation, SimTime::EPOCH, &packet)
            .expect("consumer ingress");
    }
    settle(&mut simulation);
    let after = read_resources(&simulation);
    let account = ResourceAccountId::new("test:account:source").expect("id");
    assert_eq!(after.accounts[&account].balance, 90);
    assert_eq!(after.consumptions.len(), 1);
    assert_eq!(after.conservation.admitted_consumption, 10);
    assert!(
        !simulation
            .events()
            .iter()
            .any(|event| ResourceIngressSkipV1::from_event(event).is_some())
    );
    assert_eq!(
        resource_settle_fallback_count(simulation.plugin_host_diagnostics()),
        0
    );
}

/// Settles one boundary that admits `packet`, which must be skipped as a
/// packet that fails its settlement checks, and returns the skip's detail.
fn skipped(simulation: &mut Canwu, packet: &ResourceAdapterOperationV1, fault: &str) -> String {
    let queued = enqueue_resource_adapter_operation(simulation, SimTime::EPOCH, packet)
        .expect("untrusted packet ingress");
    simulation
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .unwrap_or_else(|error| panic!("{fault} failed its boundary: {error:?}"));
    let event = simulation
        .events()
        .iter()
        .rev()
        .find(|event| ResourceIngressSkipV1::from_event(event).is_some())
        .unwrap_or_else(|| panic!("{fault} left no skip event"));
    assert_eq!(
        ResourceIngressSkipV1::from_event(event),
        Some(ResourceIngressSkipV1 {
            ingress: queued.ingress_id,
            reason: ResourceIngressSkipReasonV1::FailedSettlementChecks,
            operation_key: Some(packet.request.operation_key()),
            deferred_until: None,
        }),
        "{fault}"
    );
    event.summary.clone()
}
#[test]
fn malformed_authorizations_and_forged_packets_roll_back_without_spending_lease() {
    // Each fault is refused by the check that names it in the skip event.
    for (fault, expected) in [
        ("retired", "does not uniquely authorize"),
        ("wrong-demand", "does not uniquely authorize"),
        ("ambiguous", "(matches=2)"),
        (
            "digest",
            "consumption intent is empty, inconsistent, or forged",
        ),
        ("missing", "has no typed resource consumption intents"),
        ("oversized", "exceeds max_operation_outcomes"),
    ] {
        let (mut simulation, packet, _) = prepared(fault);
        let before = read_resources(&simulation);
        let detail = skipped(&mut simulation, &packet, fault);
        assert!(
            detail.contains(expected),
            "{fault}: {detail} does not name its check"
        );
        assert_eq!(
            before,
            read_resources(&simulation),
            "{fault} spent resources or lease capacity"
        );
    }
    for fault in [
        "operation",
        "quantity",
        "account-revision",
        "consumption-id",
        "provider",
        "stale-source",
        "time",
    ] {
        let (mut simulation, mut packet, old_source) = prepared("valid");
        let ResourceOperationRequestV1::Consume(request) = &mut packet.request else {
            unreachable!()
        };
        match fault {
            "operation" => {
                request.operation_key =
                    ResourceOperationKey::new("fixture:forged-operation").expect("id");
            }
            "quantity" => request.allocation.quantity += 1,
            "account-revision" => {
                request.expected_account_revision =
                    request.expected_account_revision.next().expect("revision");
            }
            "consumption-id" => {
                request.consumption_id =
                    ResourceConsumptionId::new("fixture:forged-consumption").expect("id");
            }
            "provider" => packet.provider_plugin = "fixture-impostor".to_owned(),
            "stale-source" => {
                packet.provider_source = old_source.clone();
                request.consumer_evidence = old_source;
            }
            "time" => request.at = SimTime::EPOCH + SimDuration::minutes(1),
            _ => unreachable!(),
        }
        let before = read_resources(&simulation);
        skipped(&mut simulation, &packet, fault);
        assert_eq!(
            before,
            read_resources(&simulation),
            "{fault} spent resources or lease capacity"
        );
    }
}

/// Sends the provider's consumption for minute 60, against the demand
/// expiring at `expires_at`, as the only packet of the boundary at minute 60,
/// and returns the root after that boundary and the consumption's operation
/// key.
///
/// A completion lease is certified for its own boundary's time and a
/// consumption redeems it only at that time, so while the demand is live at
/// minute 60 the provider takes its lease there. A demand that expires at
/// minute 60 has expired before any packet of a boundary at minute 60
/// settles, so no lease can lock it at that time: the provider's packet
/// carries the lease it took at the epoch.
fn consume_at_minute_60(expires_at: SimTime) -> (ResourceState, ResourceOperationKey) {
    let at = SimTime::EPOCH + SimDuration::minutes(60);
    let setup_at = if expires_at > at { at } else { SimTime::EPOCH };
    let (mut simulation, mut packet, _) = prepared_expiring("valid", expires_at, setup_at);
    let ResourceOperationRequestV1::Consume(request) = &mut packet.request else {
        panic!("the prepared packet is a consumption");
    };
    request.at = at;
    let operation_key = request.operation_key.clone();
    // The setup's lease activation can leave its completion expiry tick
    // pending at the setup's time, and a boundary cannot step past earlier
    // canonical ingress: settle what is due before minute 60 first, at its
    // own time.
    for _ in 0..4 {
        let Some(due) = simulation
            .pending_ingress()
            .map(|ingress| ingress.due_at)
            .filter(|due| *due < at)
            .min()
        else {
            break;
        };
        simulation
            .settle_boundary(BoundaryRequest::at(due))
            .expect("the setup's pending work settles");
    }
    assert!(
        simulation
            .pending_ingress()
            .all(|ingress| ingress.due_at >= at),
        "nothing is left due before minute 60"
    );
    let before = read_resources(&simulation);
    let demand = ResourceDemandId::new("fixture:demand").expect("id");
    let account = ResourceAccountId::new("test:account:source").expect("id");
    assert!(matches!(
        before.demands[&demand].status,
        DemandStatus::Open | DemandStatus::PartiallyFulfilled
    ));
    assert_eq!(
        before
            .account_quantities(&account)
            .expect("account")
            .reserved,
        10
    );
    enqueue_resource_adapter_operation(&mut simulation, at, &packet).expect("consumer ingress");
    simulation
        .settle_boundary(BoundaryRequest::at(at))
        .expect("a consumption never fails its boundary");
    let after = read_resources(&simulation);
    after.validate().expect("conservation and lease invariants");
    (after, operation_key)
}

/// G-122, CM Design's test (c): a consumption the provider sends for the
/// demand's expiry instant settles in the boundary at that instant, after
/// the demand has expired there: it debits nothing and fills nothing, and
/// the demand reads `Expired` with its reservation released. No allocation
/// pass and no wake is admitted; the consumption's own packet starts the
/// boundary, and the lifecycle expires the demand before settling it. The
/// control: the same consumption, under a lease the provider takes at
/// minute 60, against a demand that expires a minute later applies.
#[test]
fn a_consumption_at_the_demand_expiry_instant_finds_the_demand_expired() {
    let demand = ResourceDemandId::new("fixture:demand").expect("id");
    let account = ResourceAccountId::new("test:account:source").expect("id");

    let (after, _) = consume_at_minute_60(SimTime::EPOCH + SimDuration::minutes(61));
    assert_eq!(after.demands[&demand].fulfilled, 10);
    assert_ne!(after.demands[&demand].status, DemandStatus::Expired);
    assert_eq!(after.consumptions.len(), 1);
    assert_eq!(after.conservation.admitted_consumption, 10);
    assert_eq!(after.accounts[&account].balance, 90);

    let (after, operation_key) = consume_at_minute_60(SimTime::EPOCH + SimDuration::minutes(60));
    assert_eq!(after.demands[&demand].status, DemandStatus::Expired);
    assert_eq!(after.demands[&demand].fulfilled, 0);
    assert!(after.consumptions.is_empty());
    assert_eq!(after.conservation.admitted_consumption, 0);
    assert_eq!(after.accounts[&account].balance, 100);
    let quantities = after.account_quantities(&account).expect("account");
    assert_eq!((quantities.reserved, quantities.available), (0, 100));
    assert!(
        after
            .outcomes
            .get(&operation_key)
            .is_none_or(|outcome| outcome.status != ResourceOperationStatus::Applied)
    );
}
