#![allow(clippy::manual_let_else, clippy::match_wildcard_for_single_variants)]
#![allow(clippy::similar_names, clippy::too_many_lines)]

use canwu_api::{
    BoundaryRequest, CommandEnvelope, CommandOutcome, CommandRequest, CommandRequestId,
    DomainRecord, DomainRecordClass, DomainRecordKind, DomainRecordLifecycle, DomainRecordRef,
    DomainRecordVersionRef, DomainRecordVersionSource, EntityRef, ErrorCode, EvidenceRef, Issuer,
    KnowledgeHolderRef, PersonId, Scenario, SimDuration, SimTime,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::RwLock;

/// The provider of the external `test.provider.execution` records a
/// scenario holds, under the owner name those records carry. It registers
/// their schema, which every current record needs for a run to seal.
struct ProviderFixture(&'static str);

impl canwu_api::SimulationPlugin for ProviderFixture {
    fn name(&self) -> &'static str {
        self.0
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000e1"
    }

    fn register(
        &self,
        registrar: &mut canwu_api::PluginRegistrar<'_>,
    ) -> Result<(), canwu_api::CanwuError> {
        registrar.register_record_schema(canwu_api::DomainRecordSchema::new(
            DomainRecordKind::new("test.provider", "execution"),
            DomainRecordClass::Record,
        ))
    }
}

fn digest(value: char) -> String {
    value.to_string().repeat(64)
}

fn canonical_test_digest<T: serde::Serialize>(domain: &str, value: &T) -> String {
    let bytes = serde_json::to_vec(value).expect("canonical test encoding");
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain.as_bytes());
    hasher.update(&[0]);
    hasher.update(&bytes);
    hasher.finalize().to_hex().to_string()
}

fn holder(value: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(value))
}

fn external_version(id: &str) -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new("test.provider", "execution", id),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}

/// An external record version a boundary established. Only such a version
/// is declared as payload-required evidence: an initial-scenario one stays
/// readable after any seal.
fn established_version(id: &str) -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new("test.provider", "execution", id),
        version: 1,
        established_by: DomainRecordVersionSource::BoundaryChange {
            boundary: canwu_api::BoundaryId::new(1),
            change_index: 0,
        },
    }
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
    account: ResourceAccountId,
    destination: ResourceAccountId,
    resource: ResourceDefinitionRevisionId,
    unit: ResourceUnitRevisionId,
    floor: ProtectedFloorPolicyRevisionId,
    scope: ResourceScopeId,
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
        account,
        destination,
        resource,
        unit,
        floor: floor_id,
        scope,
    }
}

fn complete_external_participant(
    state: &mut ResourceState,
    suffix: &str,
) -> CompletionLeaseAcquisitionId {
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("test:external-completion:{suffix}"))
            .expect("acquisition");
    let operation_key = ResourceOperationKey::new(format!("test:external-operation:{suffix}"))
        .expect("operation key");
    let coordinator_source = external_version(&format!("external-completion-{suffix}"));
    let target = CompletionLockedTargetV1::ExternalRecord {
        version: coordinator_source.clone(),
    };
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    let envelope_digest = digest('e');
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test.provider".to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: operation_key.clone(),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope_digest.clone(),
                    recipe: recipe.clone(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: CompletionCapacityGrantId::new(format!(
                        "test:external-grant:{suffix}"
                    ))
                    .expect("grant"),
                    target_versions: vec![target.clone()],
                    current_boundary: 1,
                },
            ),
        ))
        .expect("grant external participant");
    let held = state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: held.revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope_digest.clone(),
                },
            ),
        ))
        .expect("prepare external participant");
    let prepared = state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition: acquisition.clone(),
        acquisition_revision: ResourceRevision::INITIAL,
        operation_key: operation_key.clone(),
        prepared_grants: vec![(prepared.id.clone(), prepared.revision)],
        locked_target_versions: vec![target],
        recipe_digest: recipe.digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: envelope_digest,
        activation_boundary: 3,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    )
    .expect("certificate digest");
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source,
                    certificate,
                    at: SimTime::EPOCH,
                },
            ),
        ))
        .expect("consume external participant");
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::CompleteExternalParticipant(
                CompleteExternalCompletionParticipantGrantV1 {
                    acquisition: acquisition.clone(),
                    operation_key,
                },
            ),
        ))
        .expect("complete external participant");
    acquisition
}

fn demand(
    id: &str,
    requested: u64,
    minimum: u64,
    partial: PartialFulfillmentPolicy,
    fixture: &Fixture,
    override_class: Option<&str>,
) -> ResourceDemand {
    ResourceDemand {
        id: ResourceDemandId::new(id).expect("demand"),
        revision: ResourceRevision::INITIAL,
        requester: holder(1),
        source_policy: ResourceDemandSourcePolicyV1::default(),
        resource_revision: fixture.resource.clone(),
        unit_revision: fixture.unit.clone(),
        requested,
        fulfilled: 0,
        minimum_useful: minimum,
        partial_fulfillment: partial,
        alternative_group: None,
        due_at: SimTime::EPOCH,
        expires_at: SimTime::EPOCH + SimDuration::days(10),
        priority: 10,
        tie_break: ResourceTieBreakKey::new(format!("test:tie:{id}")).expect("tie"),
        admitted_sequence: 0,
        protected_floor_policy: Some(fixture.floor.clone()),
        protection_override_class: override_class.map(str::to_owned),
        status: DemandStatus::Open,
        rejection_reason: None,
    }
}

fn allocate(state: &mut ResourceState, key: &str) -> ResourceOperationOutcome {
    let revision = state.state_revision;
    state
        .apply_operation(&ResourceOperationRequestV1::Allocate(
            ResourceAllocationRequestV1 {
                operation_key: ResourceOperationKey::new(key).expect("key"),
                expected_state_revision: revision,
                at: SimTime::EPOCH,
                candidate_limit: 32,
            },
        ))
        .expect("allocate")
}

fn only_leg(state: &ResourceState) -> ResourceAllocationLegVersionV1 {
    state
        .allocation_legs
        .values()
        .next()
        .map(Into::into)
        .expect("allocation leg")
}

fn activate_certificate(
    state: &mut ResourceState,
    suffix: &str,
    operation_key: ResourceOperationKey,
    targets: Vec<CompletionLockedTargetV1>,
    at: SimTime,
    boundary: u64,
) -> CompletionLeaseActivationCertificateV1 {
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("test:lease:{suffix}")).expect("acquisition");
    let acquire = RequestCompletionLeaseV1 {
        id: acquisition.clone(),
        operation_key,
        holder: holder(1),
        operation_namespace: "test.resource".to_owned(),
        eligibility_time: at,
        eligibility_envelope: EligibilityEnvelopeV1::new(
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
    };
    let outcome = state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(acquire),
        ))
        .expect("acquire");
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    let grant_id =
        CompletionCapacityGrantId::new(format!("test:grant:{suffix}")).expect("grant id");
    let acquisition_revision = state.completion_leases.acquisitions[&acquisition].revision;
    assert_eq!(
        state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                    grant_id: grant_id.clone(),
                    acquisition: acquisition.clone(),
                    expected_acquisition_revision: acquisition_revision,
                    owner_plugin: PLUGIN_NAME.to_owned(),
                    target_versions: targets,
                    current_boundary: boundary,
                }),
            ))
            .expect("grant")
            .status,
        ResourceOperationStatus::Applied
    );
    let envelope_digest = state.completion_leases.acquisitions[&acquisition]
        .eligibility_envelope
        .digest
        .clone();
    assert_eq!(
        state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::Prepare(PrepareCompletionCapacityV1 {
                    acquisition: acquisition.clone(),
                    expected_acquisition_revision: state.completion_leases.acquisitions
                        [&acquisition]
                        .revision,
                    grant: grant_id.clone(),
                    expected_grant_revision: state.completion_leases.grants[&grant_id].revision,
                    current_boundary: boundary + 1,
                    eligibility_envelope_digest: envelope_digest.clone(),
                }),
            ))
            .expect("prepare")
            .status,
        ResourceOperationStatus::Applied
    );
    assert_eq!(
        state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::Activate(ActivateCompletionLeaseV1 {
                    acquisition: acquisition.clone(),
                    expected_acquisition_revision: state.completion_leases.acquisitions
                        [&acquisition]
                        .revision,
                    grant: grant_id.clone(),
                    expected_grant_revision: state.completion_leases.grants[&grant_id].revision,
                    at,
                    current_boundary: boundary + 2,
                    eligibility_envelope_digest: envelope_digest,
                }),
            ))
            .expect("activate")
            .status,
        ResourceOperationStatus::Applied
    );
    state.completion_leases.certificates[&acquisition].clone()
}

#[test]
fn conservation_partial_minimum_and_protected_floor_are_enforced() {
    let mut partial = fixture(100, 60);
    partial
        .state
        .install_demand(demand(
            "test:demand:partial",
            100,
            30,
            PartialFulfillmentPolicy::AcceptPartial,
            &partial,
            None,
        ))
        .expect("demand");
    assert_eq!(
        allocate(&mut partial.state, "test:allocate:partial").quantity,
        40
    );
    let quantities = partial
        .state
        .account_quantities(&partial.account)
        .expect("quantities");
    assert_eq!(
        (
            quantities.available,
            quantities.reserved,
            quantities.protected
        ),
        (0, 40, 60)
    );
    // The acquisition reserves its full bounded terminal path. Once activated,
    // unrelated new work sees archive backpressure, while the already-leased
    // debit below can still consume the reserved receipt slots.
    partial.state.limits.max_archive_candidates = 19;
    let allocation = only_leg(&partial.state);
    let leg = partial.state.allocation_legs[&allocation.id].clone();
    let consumer = established_version("partial-consumer");
    let key = ResourceOperationKey::new("test:consume:partial").expect("key");
    let certificate = activate_certificate(
        &mut partial.state,
        "consume-partial",
        key.clone(),
        vec![
            CompletionLockedTargetV1::Account {
                id: partial.account.clone(),
                revision: ResourceRevision::INITIAL,
            },
            CompletionLockedTargetV1::AllocationLeg {
                id: allocation.id.clone(),
                revision: allocation.revision,
            },
            CompletionLockedTargetV1::Demand {
                id: leg.demand,
                revision: leg.demand_revision,
            },
            CompletionLockedTargetV1::ExternalRecord {
                version: consumer.clone(),
            },
        ],
        SimTime::EPOCH,
        10,
    );
    assert!(partial.state.continuation.active);
    assert!(
        partial
            .state
            .continuation
            .dependencies
            .contains(&EvidenceRef::DomainRecordVersion(consumer.clone()))
    );
    assert!(matches!(
        partial
            .state
            .apply_operation(&ResourceOperationRequestV1::CancelDemand(
                ResourceCancelDemandRequestV1 {
                    operation_key: ResourceOperationKey::new("test:blocked:new-work").expect("key"),
                    demand: ResourceDemandId::new("test:missing:blocked").expect("demand"),
                    expected_demand_revision: ResourceRevision::INITIAL,
                },
            )),
        Err(ResourceError::LimitExceeded(_))
    ));
    let outcome = partial
        .state
        .apply_operation(&ResourceOperationRequestV1::Consume(
            ResourceConsumptionRequestV1 {
                operation_key: key,
                consumption_id: ResourceConsumptionId::new("test:consumption:partial")
                    .expect("consumption"),
                allocation,
                expected_account_revision: ResourceRevision::INITIAL,
                consumer_evidence: consumer.clone(),
                at: SimTime::EPOCH,
                completion_certificate: certificate,
            },
        ))
        .expect("consume");
    assert_eq!((outcome.quantity, outcome.remainder), (40, 60));
    assert!(!partial.state.continuation.active);
    assert_eq!(
        partial
            .state
            .consumptions
            .values()
            .next()
            .expect("terminal consumption receipt")
            .consumer_evidence,
        consumer
    );
    assert_eq!(partial.state.accounts[&partial.account].balance, 60);
    partial.state.validate().expect("valid state");

    let mut minimum = fixture(30, 0);
    minimum
        .state
        .install_demand(demand(
            "test:demand:minimum",
            50,
            40,
            PartialFulfillmentPolicy::AcceptPartial,
            &minimum,
            None,
        ))
        .expect("minimum demand");
    assert_eq!(
        allocate(&mut minimum.state, "test:allocate:minimum").quantity,
        0
    );
    assert_eq!(
        minimum
            .state
            .demands
            .values()
            .next()
            .expect("demand")
            .status,
        DemandStatus::RejectedMinimum
    );
    minimum.state.validate().expect("minimum state");

    let mut emergency = fixture(100, 60);
    emergency
        .state
        .install_demand(demand(
            "test:demand:emergency",
            80,
            50,
            PartialFulfillmentPolicy::AcceptPartial,
            &emergency,
            Some("emergency"),
        ))
        .expect("emergency demand");
    assert_eq!(
        allocate(&mut emergency.state, "test:allocate:emergency").quantity,
        80
    );
}

fn transfer_fixture(suffix: &str) -> (Fixture, ResourceAllocationLegVersionV1) {
    let mut value = fixture(100, 0);
    value
        .state
        .install_demand(demand(
            &format!("test:demand:{suffix}"),
            30,
            30,
            PartialFulfillmentPolicy::RejectPartial,
            &value,
            None,
        ))
        .expect("transfer demand");
    allocate(&mut value.state, &format!("test:allocate:{suffix}"));
    let leg = only_leg(&value.state);
    (value, leg)
}

fn start_transfer(
    value: &mut Fixture,
    leg: ResourceAllocationLegVersionV1,
    suffix: &str,
    destination: Option<ResourceAccountId>,
) -> ResourceTransferId {
    let key = ResourceOperationKey::new(format!("test:transfer-start:{suffix}")).expect("key");
    let exact = value.state.allocation_legs[&leg.id].clone();
    let certificate = activate_certificate(
        &mut value.state,
        &format!("transfer-start-{suffix}"),
        key.clone(),
        vec![
            CompletionLockedTargetV1::Account {
                id: value.account.clone(),
                revision: ResourceRevision::INITIAL,
            },
            CompletionLockedTargetV1::AllocationLeg {
                id: leg.id.clone(),
                revision: leg.revision,
            },
            CompletionLockedTargetV1::Demand {
                id: exact.demand,
                revision: exact.demand_revision,
            },
        ],
        SimTime::EPOCH,
        20,
    );
    let id = ResourceTransferId::new(format!("test:transfer:{suffix}")).expect("transfer");
    assert_eq!(
        value
            .state
            .apply_operation(&ResourceOperationRequestV1::BeginTransfer(
                ResourceTransferStartRequestV1 {
                    operation_key: key,
                    transfer_id: id.clone(),
                    allocation: leg,
                    expected_account_revision: ResourceRevision::INITIAL,
                    destination,
                    at: SimTime::EPOCH,
                    completion_certificate: certificate,
                },
            ))
            .expect("start transfer")
            .status,
        ResourceOperationStatus::Applied
    );
    id
}

fn advance_transfer(
    value: &mut Fixture,
    transfer: &ResourceTransferId,
    suffix: &str,
    progress: TransferProgressV1,
) {
    let evidence = established_version(&format!("transport-{suffix}"));
    advance_transfer_with(value, transfer, suffix, progress, &evidence);
    assert!(value.state.continuation.active);
    assert!(
        value
            .state
            .continuation
            .dependencies
            .contains(&EvidenceRef::DomainRecordVersion(evidence))
    );
}

/// Advances `transfer` citing `evidence` as its transport evidence.
fn advance_transfer_with(
    value: &mut Fixture,
    transfer: &ResourceTransferId,
    suffix: &str,
    progress: TransferProgressV1,
    evidence: &DomainRecordVersionRef,
) {
    let revision = value.state.transfers[transfer].revision;
    let outcome = value
        .state
        .apply_operation(&ResourceOperationRequestV1::AdvanceTransfer(
            ResourceTransferProgressRequestV1 {
                operation_key: ResourceOperationKey::new(format!("test:advance:{suffix}"))
                    .expect("key"),
                transfer: transfer.clone(),
                expected_transfer_revision: revision,
                progress,
                transport: TransportExecutionLink {
                    execution: canwu_api::TransportExecutionId(1),
                    itinerary_revision: canwu_api::ItineraryRevisionId(1),
                    leg_execution: None,
                    handoff: None,
                    capacity_booking: None,
                },
                transport_evidence: evidence.clone(),
            },
        ))
        .expect("advance");
    assert_eq!(outcome.exact_evidence, vec![evidence.clone()]);
}

/// A run whose root holds a transfer in flight, citing an initial-scenario
/// record version as its transport evidence, seals before its first
/// boundary and continues as its unsealed fork does. The root does not
/// declare that version: it stays readable after any seal, and the engine
/// refuses to have it declared.
#[test]
fn a_run_citing_initial_scenario_evidence_seals_before_its_first_boundary() {
    let (mut value, leg) = transfer_fixture("sealed");
    let transfer = start_transfer(&mut value, leg, "sealed", None);
    let evidence = external_version("transport-sealed");
    advance_transfer_with(
        &mut value,
        &transfer,
        "sealed",
        TransferProgressV1::InTransit,
        &evidence,
    );
    assert!(
        !value
            .state
            .continuation
            .dependencies
            .contains(&EvidenceRef::DomainRecordVersion(evidence.clone()))
    );
    let provider = DomainRecord {
        reference: evidence.record.clone(),
        owner: "test-provider".to_owned(),
        class: DomainRecordClass::Record,
        version: 1,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({"transport": "sealed"}),
        references: Vec::new(),
    };
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(
            [vec![provider], value.state.into_records().expect("record")].concat(),
        );
    let plugin = ResourcePlugin::default();
    let mut unsealed = canwu_api::Canwu::new_with_plugins(
        47,
        scenario,
        &[&ProviderFixture("test-provider"), &plugin],
    )
    .expect("resource runtime");
    enqueue_resource_completion_expiry_tick(&mut unsealed, SimTime::EPOCH).expect("expiry ingress");
    let mut sealed = unsealed.fork().into_compacted().expect("compact interface");
    sealed
        .seal_evidence()
        .expect("the run seals before its first boundary")
        .expect("the queued work seals");
    for minute in 0..3 {
        let at = SimTime::EPOCH + SimDuration::minutes(minute);
        assert_eq!(
            sealed
                .settle_boundary(BoundaryRequest::at(at))
                .expect("sealed boundary"),
            unsealed
                .settle_boundary(BoundaryRequest::at(at))
                .expect("unsealed boundary")
        );
        assert_eq!(sealed.checkpoint_hash(), unsealed.checkpoint_hash());
    }
}

fn terminal_certificate(
    value: &mut Fixture,
    transfer: &ResourceTransferId,
    suffix: &str,
    key: &ResourceOperationKey,
    mut targets: Vec<CompletionLockedTargetV1>,
) -> CompletionLeaseActivationCertificateV1 {
    targets.push(CompletionLockedTargetV1::Transfer {
        id: transfer.clone(),
        revision: value.state.transfers[transfer].revision,
    });
    activate_certificate(
        &mut value.state,
        suffix,
        key.clone(),
        targets,
        SimTime::EPOCH + SimDuration::minutes(1),
        40,
    )
}

#[test]
fn transfer_loss_return_duplicate_and_exact_acceptance_preserve_escrow() {
    let (mut lost, leg) = transfer_fixture("lost");
    let transfer = start_transfer(&mut lost, leg, "lost", None);
    advance_transfer(&mut lost, &transfer, "lost", TransferProgressV1::InTransit);
    let key = ResourceOperationKey::new("test:transfer-loss").expect("key");
    let cause = external_version("loss-cause");
    let certificate = terminal_certificate(
        &mut lost,
        &transfer,
        "loss-terminal",
        &key,
        vec![CompletionLockedTargetV1::ExternalRecord {
            version: cause.clone(),
        }],
    );
    let request =
        ResourceOperationRequestV1::CompleteTransfer(ResourceTransferDispositionRequestV1 {
            operation_key: key,
            transfer: transfer.clone(),
            expected_transfer_revision: lost.state.transfers[&transfer].revision,
            at: SimTime::EPOCH + SimDuration::minutes(1),
            disposition: ResourceTransferDispositionV1::Lose {
                loss_id: ResourceLossId::new("test:loss:transfer").expect("loss"),
                cause: EvidenceRef::DomainRecordVersion(cause),
            },
            exact_transport_evidence: None,
            completion_certificate: certificate,
        });
    let first = lost.state.apply_operation(&request).expect("loss");
    assert_eq!(
        first,
        lost.state.apply_operation(&request).expect("duplicate")
    );
    assert_eq!(lost.state.accounts[&lost.account].balance, 70);
    assert_eq!(lost.state.transfers[&transfer].escrow, 0);
    lost.state.validate().expect("loss state");

    let (mut returned, leg) = transfer_fixture("returned");
    let transfer = start_transfer(&mut returned, leg, "returned", None);
    advance_transfer(
        &mut returned,
        &transfer,
        "return",
        TransferProgressV1::ReturnPending,
    );
    let key = ResourceOperationKey::new("test:transfer-return").expect("key");
    let expected_source_revision = returned.state.accounts[&returned.account].revision;
    let source_account = returned.account.clone();
    let certificate = terminal_certificate(
        &mut returned,
        &transfer,
        "return-terminal",
        &key,
        vec![CompletionLockedTargetV1::Account {
            id: source_account,
            revision: expected_source_revision,
        }],
    );
    let transfer_revision = returned.state.transfers[&transfer].revision;
    returned
        .state
        .apply_operation(&ResourceOperationRequestV1::CompleteTransfer(
            ResourceTransferDispositionRequestV1 {
                operation_key: key,
                transfer: transfer.clone(),
                expected_transfer_revision: transfer_revision,
                at: SimTime::EPOCH + SimDuration::minutes(1),
                disposition: ResourceTransferDispositionV1::Return {
                    expected_source_revision,
                },
                exact_transport_evidence: None,
                completion_certificate: certificate,
            },
        ))
        .expect("return");
    assert_eq!(returned.state.accounts[&returned.account].balance, 100);
    returned.state.validate().expect("return state");

    let (mut accepted, leg) = transfer_fixture("accept");
    let destination = accepted.destination.clone();
    let transfer = start_transfer(&mut accepted, leg, "accept", Some(destination.clone()));
    advance_transfer(
        &mut accepted,
        &transfer,
        "accept-1",
        TransferProgressV1::InTransit,
    );
    advance_transfer(
        &mut accepted,
        &transfer,
        "accept-2",
        TransferProgressV1::ArrivalPending,
    );
    let evidence = external_version("acceptance");
    let key = ResourceOperationKey::new("test:transfer-accept-forged").expect("key");
    let certificate = terminal_certificate(
        &mut accepted,
        &transfer,
        "accept-terminal",
        &key,
        vec![
            CompletionLockedTargetV1::Account {
                id: destination.clone(),
                revision: ResourceRevision::INITIAL,
            },
            CompletionLockedTargetV1::ExternalRecord {
                version: evidence.clone(),
            },
        ],
    );
    let acceptance = ResourceTransportAcceptanceV1 {
        evidence,
        execution: accepted.state.transfers[&transfer]
            .transport
            .clone()
            .expect("transport"),
        destination: destination.clone(),
        quantity: 30,
        accepted_at: SimTime::EPOCH + SimDuration::minutes(1),
        semantic_digest: String::new(),
    }
    .seal()
    .expect("acceptance");
    let transfer_revision = accepted.state.transfers[&transfer].revision;
    let rejected = accepted
        .state
        .apply_operation(&ResourceOperationRequestV1::CompleteTransfer(
            ResourceTransferDispositionRequestV1 {
                operation_key: key,
                transfer,
                expected_transfer_revision: transfer_revision,
                at: SimTime::EPOCH + SimDuration::minutes(1),
                disposition: ResourceTransferDispositionV1::Accept {
                    destination: destination.clone(),
                    expected_destination_revision: ResourceRevision::INITIAL,
                    acceptance,
                },
                exact_transport_evidence: None,
                completion_certificate: certificate,
            },
        ))
        .expect("durable rejection");
    assert_eq!(rejected.status, ResourceOperationStatus::Rejected);
    assert_eq!(accepted.state.accounts[&destination].balance, 0);
}

#[test]
fn transfer_cancellation_preserves_escrow_until_the_reserved_return_settles() {
    let (mut value, leg) = transfer_fixture("cancelled");
    let transfer = start_transfer(&mut value, leg, "cancelled", None);
    advance_transfer(
        &mut value,
        &transfer,
        "cancelled-in-transit",
        TransferProgressV1::InTransit,
    );
    let cancellation =
        ResourceOperationRequestV1::CancelTransfer(ResourceTransferCancellationRequestV1 {
            operation_key: ResourceOperationKey::new("test:transfer-cancel").expect("key"),
            transfer: transfer.clone(),
            expected_transfer_revision: value.state.transfers[&transfer].revision,
            at: SimTime::EPOCH,
        });
    let first = value
        .state
        .apply_operation(&cancellation)
        .expect("cancel transfer");
    assert_eq!(
        first,
        value
            .state
            .apply_operation(&cancellation)
            .expect("duplicate cancellation")
    );
    assert_eq!(
        value.state.transfers[&transfer].state,
        ResourceTransferState::ReturnPending
    );
    assert_eq!(value.state.transfers[&transfer].escrow, 30);
    assert_eq!(value.state.accounts[&value.account].balance, 70);

    let key = ResourceOperationKey::new("test:cancelled-transfer-return").expect("key");
    let source_revision = value.state.accounts[&value.account].revision;
    let account = value.account.clone();
    let certificate = terminal_certificate(
        &mut value,
        &transfer,
        "cancelled-transfer-return",
        &key,
        vec![CompletionLockedTargetV1::Account {
            id: account,
            revision: source_revision,
        }],
    );
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::CompleteTransfer(
            ResourceTransferDispositionRequestV1 {
                operation_key: key,
                transfer: transfer.clone(),
                expected_transfer_revision: value.state.transfers[&transfer].revision,
                at: SimTime::EPOCH + SimDuration::minutes(1),
                disposition: ResourceTransferDispositionV1::Return {
                    expected_source_revision: source_revision,
                },
                exact_transport_evidence: None,
                completion_certificate: certificate,
            },
        ))
        .expect("settle cancelled return");
    assert_eq!(value.state.accounts[&value.account].balance, 100);
    assert_eq!(value.state.transfers[&transfer].escrow, 0);
    assert_eq!(
        value.state.transfers[&transfer].state,
        ResourceTransferState::Returned
    );
    value.state.validate().expect("cancelled transfer state");
}

#[test]
fn admitted_transfer_terminal_work_keeps_hot_outcome_capacity_reserved() {
    let (mut value, leg) = transfer_fixture("outcome-reserve");
    value.state.limits.max_operation_outcomes = 40;
    let transfer = start_transfer(&mut value, leg, "outcome-reserve", None);
    advance_transfer(
        &mut value,
        &transfer,
        "outcome-reserve-return",
        TransferProgressV1::ReturnPending,
    );
    let key = ResourceOperationKey::new("test:outcome-reserve-return").expect("key");
    let source_revision = value.state.accounts[&value.account].revision;
    let account = value.account.clone();
    let certificate = terminal_certificate(
        &mut value,
        &transfer,
        "outcome-reserve-terminal",
        &key,
        vec![CompletionLockedTargetV1::Account {
            id: account,
            revision: source_revision,
        }],
    );
    let blocked = value
        .state
        .apply_operation(&ResourceOperationRequestV1::CreateAccount(
            ResourceCreateAccountRequestV1 {
                operation_key: ResourceOperationKey::new("test:outcome-reserve-unrelated")
                    .expect("key"),
                account: ResourceAccount {
                    id: ResourceAccountId::new("test:account:unrelated").expect("account"),
                    revision: ResourceRevision::INITIAL,
                    custodian: holder(1),
                    resource_revision: value.resource.clone(),
                    unit_revision: value.unit.clone(),
                    balance: 0,
                    capacity: Some(1),
                    protected_floor_policy: None,
                    closed: false,
                    place_scope: None,
                },
            },
        ));
    assert!(matches!(blocked, Err(ResourceError::LimitExceeded(_))));

    value
        .state
        .apply_operation(&ResourceOperationRequestV1::CompleteTransfer(
            ResourceTransferDispositionRequestV1 {
                operation_key: key,
                transfer: transfer.clone(),
                expected_transfer_revision: value.state.transfers[&transfer].revision,
                at: SimTime::EPOCH + SimDuration::minutes(1),
                disposition: ResourceTransferDispositionV1::Return {
                    expected_source_revision: source_revision,
                },
                exact_transport_evidence: None,
                completion_certificate: certificate,
            },
        ))
        .expect("reserved terminal outcome must settle");
    assert_eq!(value.state.accounts[&value.account].balance, 100);
}

#[test]
fn named_terminal_report_reservation_publishes_the_last_real_hot_slot() {
    let mut value = fixture(10, 0);
    let report_source = external_version("full-cap-report-source");
    let observation_revision = value.state.state_revision;
    for ordinal in 0..ResourceLimitsV1::MAX_HOLDERS {
        let grant = ResourceReportGrantId::new(format!("test:report-grant:full-cap:{ordinal:04}"))
            .expect("report grant");
        value
            .state
            .install_report_grant(ResourceReportGrantV1 {
                id: grant.clone(),
                holder: holder(1),
                scope: value.scope.clone(),
                accounts: BTreeSet::new(),
                demands: BTreeSet::new(),
                include_transfer_details: false,
                confidence_per_mille: 1_000,
                cadence_minutes: 1,
                delay_minutes: 0,
            })
            .expect("install report grant");
        value
            .state
            .record_observation_head(
                ResourceObservationHeadV1 {
                    id: ResourceObservationHeadId::new(format!(
                        "test:observation:full-cap:{ordinal:04}"
                    ))
                    .expect("observation"),
                    revision: ResourceRevision::INITIAL,
                    provider_plugin: "test-provider".to_owned(),
                    provider_version: "1".to_owned(),
                    provider_semantic_hash: digest('f'),
                    provider_source: report_source.clone(),
                    holder: holder(1),
                    grant,
                    provider_state_revision: observation_revision,
                    observed_at: SimTime::EPOCH,
                    confidence_per_mille: 1_000,
                    stock: Vec::new(),
                    demands: Vec::new(),
                    allocations: Vec::new(),
                    fulfillments: Vec::new(),
                    transfers: Vec::new(),
                    consumptions: Vec::new(),
                    losses: Vec::new(),
                    source_versions: vec![report_source.clone()],
                    semantic_digest: String::new(),
                }
                .seal()
                .expect("seal observation"),
            )
            .expect("record observation");
    }
    let acquisition =
        CompletionLeaseAcquisitionId::new("test:lease:full-cap-terminal-report").expect("lease");
    let operation_key =
        ResourceOperationKey::new("test:operation:full-cap-terminal-report").expect("operation");
    let completion_grant =
        CompletionCapacityGrantId::new("test:grant:full-cap-terminal-report").expect("grant");
    let envelope = EligibilityEnvelopeV1::new(
        vec![report_source.clone()],
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 1,
        holders: 1,
        bytes: 1_024,
    };
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test-provider".to_owned(),
                    coordinator_source: report_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: operation_key.clone(),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope.digest.clone(),
                    recipe: recipe.clone(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: completion_grant.clone(),
                    target_versions: vec![CompletionLockedTargetV1::Account {
                        id: value.account.clone(),
                        revision: ResourceRevision::INITIAL,
                    }],
                    current_boundary: 1,
                },
            ),
        ))
        .expect("reserve named report");
    let reserved_report = value.state.completion_report_reservations[&acquisition]
        .iter()
        .next()
        .expect("named report reservation")
        .clone();
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: report_source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: value.state.external_completion_participants.grants
                        [&acquisition]
                        .grant
                        .revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope.digest.clone(),
                },
            ),
        ))
        .expect("prepare terminal participant");
    let prepared = value.state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition: acquisition.clone(),
        acquisition_revision: ResourceRevision::INITIAL,
        operation_key: operation_key.clone(),
        prepared_grants: vec![(prepared.id.clone(), prepared.revision)],
        locked_target_versions: prepared.target_versions.clone(),
        recipe_digest: recipe.digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: envelope.digest,
        activation_boundary: 3,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_test_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    );
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source: report_source.clone(),
                    certificate,
                    at: SimTime::EPOCH,
                },
            ),
        ))
        .expect("consume terminal participant");
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::CompleteExternalParticipant(
                CompleteExternalCompletionParticipantGrantV1 {
                    acquisition: acquisition.clone(),
                    operation_key,
                },
            ),
        ))
        .expect("complete terminal participant");
    let head_id = value.state.observation_head_by_grant[&reserved_report].clone();
    let mut terminal_head = value.state.observation_heads[&head_id].clone();
    terminal_head.revision = terminal_head.revision.next().expect("head revision");
    terminal_head.provider_state_revision = value.state.state_revision;
    terminal_head.semantic_digest.clear();
    value
        .state
        .record_observation_head(terminal_head.seal().expect("terminal head"))
        .expect("record terminal observation");
    value.state.report_dirty_grants.remove(&reserved_report);
    value
        .state
        .report_due_index
        .entry(32)
        .or_default()
        .insert(reserved_report.clone());
    value.state.validate().expect("full-cap source state");

    let provider = DomainRecord {
        reference: report_source.record,
        owner: "test-provider".to_owned(),
        class: DomainRecordClass::Record,
        version: 1,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({"report": "full-cap-source"}),
        references: Vec::new(),
    };
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(
            [vec![provider], value.state.into_records().expect("record")].concat(),
        );
    let mut canwu = canwu_api::Canwu::new_with_plugins(
        41,
        scenario,
        &[
            &ProviderFixture("test-provider"),
            &ResourcePlugin::default(),
        ],
    )
    .expect("resource runtime");
    enqueue_resource_completion_expiry_tick(&mut canwu, SimTime::EPOCH)
        .expect("initial report wake boundary");
    for minute in 0..32 {
        canwu
            .settle_boundary(BoundaryRequest::at(
                SimTime::EPOCH + SimDuration::minutes(minute),
            ))
            .expect("fill ordinary report capacity");
    }
    assert_eq!(
        canwu
            .knowledge()
            .for_holder(&holder(1))
            .expect("ordinary reports")
            .len(),
        8_191
    );
    canwu
        .settle_boundary(BoundaryRequest::at(
            SimTime::EPOCH + SimDuration::minutes(32),
        ))
        .expect("publish mandatory terminal report");
    let reports = canwu
        .knowledge()
        .for_holder(&holder(1))
        .expect("full report ledger");
    assert_eq!(reports.len(), 8_192);
    assert!(reports.values().any(|record| {
        serde_json::from_value::<ResourceReportDtoV1>(record.payload.clone())
            .is_ok_and(|report| report.grant == reserved_report)
    }));
}

#[test]
fn holder_reports_use_persisted_authoritative_scope_and_reject_relabeling() {
    let mut value = fixture(75, 10);
    let grant_id = ResourceReportGrantId::new("test:report-grant:custodian").expect("grant");
    value
        .state
        .install_report_grant(ResourceReportGrantV1 {
            id: grant_id.clone(),
            holder: holder(1),
            scope: value.scope.clone(),
            accounts: BTreeSet::from([value.account.clone()]),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 900,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("grant");
    let source = external_version("observation");
    let head = ResourceObservationHeadV1 {
        id: ResourceObservationHeadId::new("test:observation:holder").expect("head"),
        revision: ResourceRevision::INITIAL,
        provider_plugin: "test-provider".to_owned(),
        provider_version: "1.0.0".to_owned(),
        provider_semantic_hash: digest('a'),
        provider_source: source.clone(),
        holder: holder(1),
        grant: grant_id.clone(),
        provider_state_revision: ResourceRevision::new(7).expect("revision"),
        observed_at: SimTime::EPOCH,
        confidence_per_mille: 800,
        stock: vec![ResourceStockObservationV1 {
            account: value.account.clone(),
            scope: value.scope.clone(),
            known_minimum: 20,
            known_maximum: 30,
            reserved: 2,
            protected: 10,
        }],
        demands: Vec::new(),
        allocations: Vec::new(),
        fulfillments: Vec::new(),
        transfers: Vec::new(),
        consumptions: Vec::new(),
        losses: Vec::new(),
        source_versions: vec![source.clone()],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("seal head");
    value
        .state
        .record_observation_head(head.clone())
        .expect("record head");
    let report = materialize_resource_report(
        &value.state,
        &holder(1),
        &grant_id,
        SimTime::EPOCH,
        SimTime::EPOCH + SimDuration::days(1),
    )
    .expect("report");
    assert_eq!(report.stock[0].known_maximum, 30);
    assert_eq!(report.stock[0].scope, value.scope);
    assert!(report.stale);
    assert!(
        materialize_resource_report(
            &value.state,
            &holder(2),
            &grant_id,
            SimTime::EPOCH,
            SimTime::EPOCH,
        )
        .is_err()
    );
    let mut forged = head;
    forged.revision = ResourceRevision::new(2).expect("revision");
    forged.stock[0].scope = ResourceScopeId::new("test:scope:distant").expect("scope");
    forged.semantic_digest.clear();
    forged = forged.seal().expect("forge digest");
    assert!(value.state.record_observation_head(forged).is_err());

    let provider = DomainRecord {
        reference: source.record.clone(),
        owner: "test-provider".to_owned(),
        class: DomainRecordClass::Record,
        version: 1,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({"observation": "persisted"}),
        references: Vec::new(),
    };
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(1)),
            EntityRef::Person(PersonId::new(2)),
        ],
    )
    .with_domain_records(
        [
            vec![provider],
            value.state.into_records().expect("resource record"),
        ]
        .concat(),
    );
    let canwu = canwu_api::Canwu::new_with_plugins(3, scenario, &[&ResourcePlugin::default()])
        .expect("runtime");
    let witness = resource_observation_witness(
        &canwu,
        &holder(1),
        &grant_id,
        ResourceObservationAdapterRevisionId::new("test:adapter:v1").expect("adapter"),
        SimTime::EPOCH,
    )
    .expect("witness");
    assert_eq!(witness.source_versions, vec![source]);
    assert_eq!(witness.stock[0].known_minimum, 20);
}

#[test]
fn report_observations_bind_authoritative_allocation_and_fulfillment_ownership() {
    let mut value = fixture(75, 0);
    let demand_id = ResourceDemandId::new("test:demand:report-owned").expect("demand");
    value
        .state
        .install_demand(demand(
            demand_id.as_str(),
            30,
            1,
            PartialFulfillmentPolicy::AcceptPartial,
            &value,
            None,
        ))
        .expect("demand");
    allocate(&mut value.state, "test:allocate:report-owned");
    let leg = value
        .state
        .allocation_legs
        .values()
        .next()
        .cloned()
        .expect("allocation");
    let fulfillment_id =
        ResourceFulfillmentId::new("test:fulfillment:report-owned").expect("fulfillment");
    let mut fulfillment = ResourceFulfillment {
        id: fulfillment_id.clone(),
        revision: ResourceRevision::INITIAL,
        demand: demand_id.clone(),
        allocation_legs: vec![leg.id.clone()],
        consumed_quantity: 10,
        remainder: 20,
        status: FulfillmentStatus::Partial,
        rejection_reason: None,
        operation_key: ResourceOperationKey::new("test:fulfillment:report-owned").expect("key"),
        semantic_digest: String::new(),
        terminal_sequence: 777,
    };
    fulfillment.semantic_digest =
        canonical_test_digest("canwu.resource.fulfillment.v1", &fulfillment);
    value
        .state
        .fulfillments
        .insert(fulfillment_id.clone(), fulfillment);
    let grant_id = ResourceReportGrantId::new("test:report-grant:owned-work").expect("grant");
    value
        .state
        .install_report_grant(ResourceReportGrantV1 {
            id: grant_id.clone(),
            holder: holder(1),
            scope: value.scope.clone(),
            accounts: BTreeSet::from([value.account.clone()]),
            demands: BTreeSet::from([demand_id]),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("grant");
    let source = external_version("report-owned");
    let head = ResourceObservationHeadV1 {
        id: ResourceObservationHeadId::new("test:observation:owned-work").expect("head"),
        revision: ResourceRevision::INITIAL,
        provider_plugin: "test-provider".to_owned(),
        provider_version: "1".to_owned(),
        provider_semantic_hash: digest('d'),
        provider_source: source.clone(),
        holder: holder(1),
        grant: grant_id,
        provider_state_revision: value.state.state_revision,
        observed_at: SimTime::EPOCH,
        confidence_per_mille: 1_000,
        stock: Vec::new(),
        demands: Vec::new(),
        allocations: vec![ResourceAllocationObservationV1 {
            allocation: leg.id.clone(),
            exact: (&leg).into(),
            status: leg.status,
        }],
        fulfillments: vec![ResourceFulfillmentObservationV1 {
            fulfillment: fulfillment_id,
            consumed: 10,
            remainder: 20,
            rejection_reason: None,
        }],
        transfers: Vec::new(),
        consumptions: Vec::new(),
        losses: Vec::new(),
        source_versions: vec![source],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("head");
    value
        .state
        .record_observation_head(head.clone())
        .expect("owned observation");
    let mut forged = head;
    forged.revision = ResourceRevision::new(2).expect("revision");
    forged.allocations[0].exact.quantity += 1;
    forged.fulfillments[0].consumed += 1;
    forged.semantic_digest.clear();
    forged = forged.seal().expect("re-seal forged observation");
    assert!(value.state.record_observation_head(forged).is_err());
}

#[test]
fn delayed_report_wakes_and_publishes_on_an_otherwise_quiet_boundary() {
    let mut value = fixture(20, 0);
    let grant_id = ResourceReportGrantId::new("test:report-grant:delayed").expect("grant");
    value
        .state
        .install_report_grant(ResourceReportGrantV1 {
            id: grant_id.clone(),
            holder: holder(1),
            scope: value.scope.clone(),
            accounts: BTreeSet::from([value.account.clone()]),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 5,
        })
        .expect("grant");
    let source = external_version("delayed-report-source");
    value
        .state
        .record_observation_head(
            ResourceObservationHeadV1 {
                id: ResourceObservationHeadId::new("test:observation:delayed").expect("head"),
                revision: ResourceRevision::INITIAL,
                provider_plugin: "test-provider".to_owned(),
                provider_version: "1".to_owned(),
                provider_semantic_hash: digest('e'),
                provider_source: source.clone(),
                holder: holder(1),
                grant: grant_id,
                provider_state_revision: value.state.state_revision,
                observed_at: SimTime::EPOCH,
                confidence_per_mille: 1_000,
                stock: vec![ResourceStockObservationV1 {
                    account: value.account.clone(),
                    scope: value.scope.clone(),
                    known_minimum: 20,
                    known_maximum: 20,
                    reserved: 0,
                    protected: 0,
                }],
                demands: Vec::new(),
                allocations: Vec::new(),
                fulfillments: Vec::new(),
                transfers: Vec::new(),
                consumptions: Vec::new(),
                losses: Vec::new(),
                source_versions: vec![source.clone()],
                semantic_digest: String::new(),
            }
            .seal()
            .expect("head"),
        )
        .expect("observation");
    let provider = DomainRecord {
        reference: source.record,
        owner: "test-provider".to_owned(),
        class: DomainRecordClass::Record,
        version: 1,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({"report": "source"}),
        references: Vec::new(),
    };
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(
            [vec![provider], value.state.into_records().expect("record")].concat(),
        );
    let plugin = ResourcePlugin::default();
    let mut canwu = canwu_api::Canwu::new_with_plugins(
        29,
        scenario,
        &[&ProviderFixture("test-provider"), &plugin],
    )
    .expect("resource runtime");
    let acquisition = lease_request(
        1,
        "test:lease:delayed-report-trigger",
        SimTime::EPOCH,
        CompletionPolicyClassV1::Guaranteed,
    );
    let acquisition = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 1,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..acquisition
    };
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::Acquire(acquisition),
    )
    .expect("trigger ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("schedule delayed report");
    assert!(canwu.knowledge().for_holder(&holder(1)).is_none());
    canwu
        .settle_boundary(BoundaryRequest::at(
            SimTime::EPOCH + SimDuration::minutes(5),
        ))
        .expect("quiet delayed-report boundary");
    assert!(
        canwu
            .knowledge()
            .for_holder(&holder(1))
            .is_some_and(|records| !records.is_empty())
    );
}

#[test]
fn prepare_revalidates_exact_local_targets_and_persists_stable_rejection() {
    let mut value = fixture(10, 0);
    let request = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 1,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        expected_participants: BTreeSet::from([
            PLUGIN_NAME.to_owned(),
            "test.other-participant".to_owned(),
        ]),
        ..lease_request(
            1,
            "test:lease:prepare-revalidation",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    let acquisition = request.id.clone();
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(request),
        ))
        .expect("acquire");
    let grant_id =
        CompletionCapacityGrantId::new("test:grant:prepare-revalidation").expect("grant");
    let other_grant =
        CompletionCapacityGrantId::new("test:grant:prepare-revalidation-other").expect("grant");
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: other_grant.clone(),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: value.state.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                owner_plugin: "test.other-participant".to_owned(),
                target_versions: vec![CompletionLockedTargetV1::Account {
                    id: value.account.clone(),
                    revision: ResourceRevision::INITIAL,
                }],
                current_boundary: 1,
            }),
        ))
        .expect("second participant grant");
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: grant_id.clone(),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: value.state.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::Account {
                    id: value.account.clone(),
                    revision: ResourceRevision::INITIAL,
                }],
                current_boundary: 1,
            }),
        ))
        .expect("grant");
    value
        .state
        .accounts
        .get_mut(&value.account)
        .expect("account")
        .revision = ResourceRevision::new(2).expect("revision");
    let envelope_digest = value.state.completion_leases.acquisitions[&acquisition]
        .eligibility_envelope
        .digest
        .clone();
    let outcome = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Prepare(PrepareCompletionCapacityV1 {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: value.state.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                grant: grant_id.clone(),
                expected_grant_revision: value.state.completion_leases.grants[&grant_id].revision,
                current_boundary: 2,
                eligibility_envelope_digest: envelope_digest,
            }),
        ))
        .expect("stable prepare result");
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    assert_eq!(
        value.state.completion_leases.grants[&grant_id].state,
        CompletionGrantStateV1::Rejected
    );
    assert_eq!(
        value.state.completion_leases.acquisitions[&acquisition].state,
        CompletionLeaseAcquisitionStateV1::Aborting
    );
    let encoded = serde_json::to_vec(&value.state).expect("restart state encoding");
    let mut restarted: ResourceState =
        serde_json::from_slice(&encoded).expect("restart state decoding");
    let cleaned = restarted
        .completion_leases
        .cleanup_aborting(16)
        .expect("zero-delay autonomous cleanup after restart");
    assert_eq!(cleaned, vec![acquisition.clone()]);
    assert_eq!(
        restarted.completion_leases.acquisitions[&acquisition].state,
        CompletionLeaseAcquisitionStateV1::Released
    );
    assert_eq!(
        restarted.completion_leases.grants[&grant_id].state,
        CompletionGrantStateV1::Released
    );
    assert_eq!(
        restarted.completion_leases.grants[&other_grant].state,
        CompletionGrantStateV1::Released
    );
    assert_eq!(restarted.completion_leases.reserved_units, 0);
}

#[test]
fn aborting_held_grant_cleans_expiry_index_before_validation() {
    let mut value = fixture(10, 0);
    let request = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 1,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..lease_request(
            1,
            "test:lease:abort-expiry-index",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    let acquisition = request.id.clone();
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(request),
        ))
        .expect("acquire");
    let grant_id = CompletionCapacityGrantId::new("test:grant:abort-expiry-index").expect("grant");
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: grant_id.clone(),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: value.state.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::Account {
                    id: value.account.clone(),
                    revision: ResourceRevision::INITIAL,
                }],
                current_boundary: 1,
            }),
        ))
        .expect("grant");
    let revision = value.state.completion_leases.acquisitions[&acquisition].revision;
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Abort(AbortCompletionLeaseV1 {
                acquisition: acquisition.clone(),
                expected_revision: revision,
                holder: holder(1),
            }),
        ))
        .expect("abort");
    value
        .state
        .completion_leases
        .cleanup_aborting(16)
        .expect("cleanup");
    value.state.validate().expect("released grant validates");
    assert!(
        !value
            .state
            .completion_leases
            .expiry_due
            .values()
            .any(|grants| grants.contains(&grant_id))
    );
}

fn lease_request(
    authority: u64,
    id: &str,
    at: SimTime,
    class: CompletionPolicyClassV1,
) -> RequestCompletionLeaseV1 {
    RequestCompletionLeaseV1 {
        id: CompletionLeaseAcquisitionId::new(id).expect("lease"),
        operation_key: ResourceOperationKey::new(format!("test:operation:{id}")).expect("key"),
        holder: holder(authority),
        operation_namespace: "test.resource".to_owned(),
        eligibility_time: at,
        eligibility_envelope: EligibilityEnvelopeV1::new(
            Vec::new(),
            BTreeMap::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("envelope"),
        recipe: CompletionCapacityRecipeV1 {
            receipts: 1,
            mutations: 1,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
        policy_class: class,
    }
}

#[test]
fn leases_enforce_abort_activation_fairness_and_same_time_cutoff() {
    let budget = budget();
    let mut book = CompletionLeaseBookV1::default();
    let guaranteed = book
        .request_acquisition(
            &budget,
            lease_request(
                1,
                "test:lease:guaranteed",
                SimTime::EPOCH,
                CompletionPolicyClassV1::Guaranteed,
            ),
        )
        .expect("guaranteed");
    assert!(
        book.request_acquisition(
            &budget,
            lease_request(
                1,
                "test:lease:same-time",
                SimTime::EPOCH,
                CompletionPolicyClassV1::Guaranteed,
            ),
        )
        .is_err()
    );
    let burst = book
        .request_acquisition(
            &budget,
            lease_request(
                2,
                "test:lease:burst",
                SimTime::EPOCH,
                CompletionPolicyClassV1::SharedBurst,
            ),
        )
        .expect("burst");
    assert_eq!(
        deterministic_completion_fairness_order([burst.clone(), guaranteed.clone()])[0],
        guaranteed.id
    );
    assert!(
        book.grant_capacity(
            &budget,
            GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("test:grant:burst").expect("grant"),
                acquisition: burst.id,
                expected_acquisition_revision: burst.revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                    version: external_version("burst"),
                }],
                current_boundary: 1,
            },
        )
        .is_err()
    );
    let grant = book
        .grant_capacity(
            &budget,
            GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("test:grant:guaranteed").expect("grant"),
                acquisition: guaranteed.id.clone(),
                expected_acquisition_revision: guaranteed.revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                    version: external_version("guaranteed"),
                }],
                current_boundary: 1,
            },
        )
        .expect("grant");
    let revision = book.acquisitions[&guaranteed.id].revision;
    assert_eq!(
        book.abort(&holder(1), &guaranteed.id, revision)
            .expect("abort"),
        "released"
    );
    assert!(book.status_for(&holder(2), &guaranteed.id).is_err());
    assert_eq!(
        book.grants[&grant.id].state,
        CompletionGrantStateV1::Released
    );

    let mut activation = CompletionLeaseBookV1::default();
    let request = activation
        .request_acquisition(
            &budget,
            lease_request(
                1,
                "test:lease:activate",
                SimTime::EPOCH,
                CompletionPolicyClassV1::Guaranteed,
            ),
        )
        .expect("request");
    let target = CompletionLockedTargetV1::ExternalRecord {
        version: external_version("activation"),
    };
    let grant = activation
        .grant_capacity(
            &budget,
            GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("test:grant:activate").expect("grant"),
                acquisition: request.id.clone(),
                expected_acquisition_revision: request.revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![target.clone()],
                current_boundary: 1,
            },
        )
        .expect("grant");
    let prepared = activation
        .prepare_capacity(PrepareCompletionCapacityV1 {
            acquisition: request.id.clone(),
            expected_acquisition_revision: activation.acquisitions[&request.id].revision,
            grant: grant.id.clone(),
            expected_grant_revision: grant.revision,
            current_boundary: 2,
            eligibility_envelope_digest: activation.acquisitions[&request.id]
                .eligibility_envelope
                .digest
                .clone(),
        })
        .expect("prepare");
    let certificate = activation
        .activate_single_owner(&request.id, &prepared.id, 3)
        .expect("activate");
    let restored: CompletionLeaseBookV1 = serde_json::from_str(
        &serde_json::to_string(&activation).expect("serialize active lease book"),
    )
    .expect("deserialize active lease book");
    restored
        .validate(&budget)
        .expect("restored active lease book");
    assert_eq!(
        activation
            .abort(
                &holder(1),
                &request.id,
                activation.acquisitions[&request.id].revision,
            )
            .expect("stable abort"),
        "already_activated"
    );
    activation
        .consume_authoritative_grant(&certificate, &grant.id, SimTime::EPOCH, &[target])
        .expect("consume");
    activation
        .complete_grant(&request.id, &grant.id)
        .expect("complete");
    activation.validate(&budget).expect("lease closure");
}

type ArchiveObjectMap = BTreeMap<(String, String), Vec<u8>>;

#[derive(Clone, Default)]
struct MemoryArchiveStore {
    objects: Arc<RwLock<ArchiveObjectMap>>,
    retention: Arc<RwLock<BTreeMap<String, ResourceArchiveRetentionHandleV1>>>,
}

impl ResourceArchiveStore for MemoryArchiveStore {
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
        let mut retention = self.retention.write().unwrap();
        let handle = retention
            .get_mut(handle_id)
            .ok_or_else(|| ResourceError::NotFound("retention handle unavailable".to_owned()))?;
        handle.phase = phase;
        Ok(())
    }
}

impl canwu_api::PluginArchiveObjectProvider for MemoryArchiveStore {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_api::CanwuError> {
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }
}

fn rehash_resource_archive_wrappers(prepared: &mut PreparedResourceArchiveBatchV1) {
    prepared.blob.content_id.clear();
    prepared.blob.content_id =
        canonical_test_digest("canwu.resource.archive-blob.v1", &prepared.blob);
    prepared.membership_page.memberships = prepared
        .blob
        .records
        .iter()
        .enumerate()
        .map(|(ordinal, record)| ResourceArchiveMembershipV1 {
            key: record.key.clone(),
            blob_id: prepared.blob.content_id.clone(),
            ordinal: u16::try_from(ordinal).expect("archive ordinal"),
            terminal_sequence: record.terminal_sequence,
            semantic_digest: record.semantic_digest.clone(),
        })
        .collect();
    prepared.membership_page.id.clear();
    prepared.membership_page.semantic_digest.clear();
    prepared.membership_page.semantic_digest = canonical_test_digest(
        "canwu.resource.archive-membership-page.v1",
        &prepared.membership_page,
    );
    prepared.membership_page.id = prepared.membership_page.semantic_digest.clone();
    prepared.temporal_page.entries = prepared
        .blob
        .records
        .iter()
        .map(|record| ResourceArchiveTemporalEntryV1 {
            terminal_sequence: record.terminal_sequence,
            key: record.key.clone(),
        })
        .collect();
    prepared
        .temporal_page
        .entries
        .sort_by_key(|entry| entry.terminal_sequence);
    prepared.temporal_page.id.clear();
    prepared.temporal_page.semantic_digest.clear();
    prepared.temporal_page.semantic_digest = canonical_test_digest(
        "canwu.resource.archive-temporal-page.v1",
        &prepared.temporal_page,
    );
    prepared.temporal_page.id = prepared.temporal_page.semantic_digest.clone();
    prepared.directory.membership_pages = vec![prepared.membership_page.id.clone()];
    prepared.directory.temporal_pages = vec![prepared.temporal_page.id.clone()];
    prepared.directory.blob_ids = vec![prepared.blob.content_id.clone()];
    prepared.directory.id.clear();
    prepared.directory.semantic_digest.clear();
    prepared.directory.semantic_digest =
        canonical_test_digest("canwu.resource.archive-directory.v1", &prepared.directory);
    prepared.directory.id = prepared.directory.semantic_digest.clone();
    prepared.retention.id = canonical_test_digest(
        "canwu.resource.archive-retention-id.v1",
        &(&prepared.expected_source_root, &prepared.directory.id),
    );
    prepared.retention.directory_root = prepared.directory.id.clone();
    prepared.retention.object_ids = BTreeMap::from([
        (
            RESOURCE_ARCHIVE_BLOB_NAMESPACE.to_owned(),
            BTreeSet::from([prepared.blob.content_id.clone()]),
        ),
        (
            RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE.to_owned(),
            BTreeSet::from([prepared.membership_page.id.clone()]),
        ),
        (
            RESOURCE_ARCHIVE_TEMPORAL_PAGE_NAMESPACE.to_owned(),
            BTreeSet::from([prepared.temporal_page.id.clone()]),
        ),
        (
            RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
            BTreeSet::from([prepared.directory.id.clone()]),
        ),
    ]);
    prepared.retention.semantic_digest.clear();
    prepared.retention.semantic_digest =
        canonical_test_digest("canwu.resource.archive-retention.v1", &prepared.retention);
}

fn rejected_operation(state: &mut ResourceState, suffix: &str) {
    let outcome = state
        .apply_operation(&ResourceOperationRequestV1::CancelDemand(
            ResourceCancelDemandRequestV1 {
                operation_key: ResourceOperationKey::new(format!("test:reject:{suffix}"))
                    .expect("key"),
                demand: ResourceDemandId::new(format!("test:missing:{suffix}")).expect("demand"),
                expected_demand_revision: ResourceRevision::INITIAL,
            },
        ))
        .expect("durable rejection");
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
}

#[test]
fn bounded_archive_backpressure_restart_and_forgery_are_explicit() {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 2;
    let mut state = ResourceState::empty(limits).expect("state");
    rejected_operation(&mut state, "one");
    rejected_operation(&mut state, "two");
    assert!(matches!(
        state.apply_operation(&ResourceOperationRequestV1::CancelDemand(
            ResourceCancelDemandRequestV1 {
                operation_key: ResourceOperationKey::new("test:reject:three").expect("key"),
                demand: ResourceDemandId::new("test:missing:three").expect("demand"),
                expected_demand_revision: ResourceRevision::INITIAL,
            },
        )),
        Err(ResourceError::LimitExceeded(_))
    ));
    let store = MemoryArchiveStore::default();
    let prepared = state
        .prepare_resource_archive(1, &store)
        .expect("prepared archive");
    let verified = prepared
        .store_and_verify(&store)
        .expect("verified archive commit");
    let mut forged_commit = verified;
    forged_commit.archived_records = 2;
    assert!(forged_commit.validate().is_err());
    let mut forged = prepared.clone();
    forged.directory.id = digest('f');
    assert!(
        forged
            .store_and_verify(&MemoryArchiveStore::default())
            .is_err()
    );

    let mut forged_membership = prepared.membership_page.clone();
    forged_membership.memberships[0].ordinal = 1;
    forged_membership.id.clear();
    forged_membership.semantic_digest.clear();
    forged_membership.semantic_digest = canonical_test_digest(
        "canwu.resource.archive-membership-page.v1",
        &forged_membership,
    );
    forged_membership.id = forged_membership.semantic_digest.clone();
    store
        .store_resource_archive_object(
            RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
            &forged_membership.id,
            &serde_json::to_vec(&forged_membership).expect("forged membership encoding"),
        )
        .expect("store internally hashed forged membership");
    let mut forged_directory = prepared.directory.clone();
    forged_directory.membership_pages = vec![forged_membership.id];
    forged_directory.id.clear();
    forged_directory.semantic_digest.clear();
    forged_directory.semantic_digest =
        canonical_test_digest("canwu.resource.archive-directory.v1", &forged_directory);
    forged_directory.id = forged_directory.semantic_digest.clone();
    assert!(authenticate_resource_archive_directory(&store, &forged_directory).is_err());

    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(state.into_records().expect("record"));
    let mut canwu = canwu_api::Canwu::new_with_plugins(11, scenario, &[&plugin]).expect("runtime");
    let mut forged_live_batch = prepared.clone();
    forged_live_batch.blob.records[0].quantity = 999;
    assert!(enqueue_resource_archive(&mut canwu, &forged_live_batch, &store).is_err());
    let receipt = enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let snapshot = canwu.snapshot_json().expect("snapshot");
    let checkpoint = canwu.checkpoint_journal().expect("checkpoint journal");
    let journal = canwu.replay_journal();
    assert!(from_resource_snapshot_json(&snapshot, &[&plugin]).is_err());
    assert!(from_resource_checkpoint_journal(checkpoint.clone(), &[&plugin]).is_err());
    assert!(replay_resource_from_journal(&[&plugin], &journal).is_err());
    from_resource_checkpoint_journal_with_archive_store(
        checkpoint.clone(),
        &[&plugin],
        Arc::new(store.clone()),
    )
    .expect("checkpoint restore authenticates archive provider");
    replay_resource_from_journal_with_archive_store(&[&plugin], &journal, Arc::new(store.clone()))
        .expect("journal replay authenticates archive provider");
    let mut restarted = from_resource_snapshot_json_with_archive_store(
        &snapshot,
        &[&plugin],
        Arc::new(store.clone()),
    )
    .expect("provider-verified restart");
    finalize_resource_archive_retention(&mut restarted, &store, &receipt)
        .expect("finalize after restart");
    restarted
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("ack boundary");
    let (_, restored) = resource_state(&restarted)
        .expect("query")
        .expect("resource state");
    assert_eq!(restored.archive_head.archived_record_count, 1);
    assert!(
        !restored
            .archive_retention_handles
            .contains_key(&receipt.retention_handle_id)
    );
    assert!(
        restored
            .terminal_archive_candidates
            .values()
            .any(|candidate| {
                matches!(
                    candidate,
                    ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(_)
                )
            })
    );
    let next_archive = restored
        .prepare_resource_archive(2, &store)
        .expect("maintenance receipt can move cold");
    assert!(next_archive.selected.iter().any(|candidate| {
        matches!(
            candidate,
            ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(_)
        )
    }));

    store.objects.write().unwrap().insert(
        (
            RESOURCE_ARCHIVE_BLOB_NAMESPACE.to_owned(),
            prepared.blob.content_id.clone(),
        ),
        b"{}".to_vec(),
    );
    assert!(
        from_resource_snapshot_json_with_archive_store(
            &snapshot,
            &[&plugin],
            Arc::new(store.clone()),
        )
        .is_err(),
        "restore must reject a provider object that no longer authenticates"
    );
    assert!(
        from_resource_checkpoint_journal_with_archive_store(
            checkpoint,
            &[&plugin],
            Arc::new(store.clone()),
        )
        .is_err()
    );
    assert!(
        replay_resource_from_journal_with_archive_store(
            &[&plugin],
            &journal,
            Arc::new(store.clone()),
        )
        .is_err()
    );
}

#[test]
fn rehashed_terminal_summaries_cannot_override_typed_archive_payloads() {
    let mut value = fixture(100, 0);
    let demand_id = ResourceDemandId::new("test:demand:typed-archive-forgery").expect("demand");
    value
        .state
        .install_demand(demand(
            demand_id.as_str(),
            30,
            30,
            PartialFulfillmentPolicy::RejectPartial,
            &value,
            None,
        ))
        .expect("install demand");
    allocate(&mut value.state, "test:allocate:typed-archive-forgery");
    let demand_revision = value.state.demands[&demand_id].revision;
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::CancelDemand(
            ResourceCancelDemandRequestV1 {
                operation_key: ResourceOperationKey::new("test:cancel:typed-archive-forgery")
                    .expect("operation key"),
                demand: demand_id,
                expected_demand_revision: demand_revision,
            },
        ))
        .expect("cancel demand");
    let prepared = value
        .state
        .prepare_resource_archive(value.state.terminal_archive_candidates.len(), &())
        .expect("prepare typed archive records");
    assert!(
        prepared
            .blob
            .records
            .iter()
            .any(|record| matches!(record.payload, ResourceTerminalArchivePayloadV1::Demand(_)))
    );
    assert!(prepared.blob.records.iter().any(|record| matches!(
        record.payload,
        ResourceTerminalArchivePayloadV1::Reservation(_)
    )));
    assert!(prepared.blob.records.iter().any(|record| matches!(
        record.payload,
        ResourceTerminalArchivePayloadV1::AllocationLeg(_)
    )));
    assert!(
        prepared
            .blob
            .records
            .iter()
            .any(|record| matches!(record.payload, ResourceTerminalArchivePayloadV1::Outcome(_)))
    );

    for ordinal in 0..prepared.blob.records.len() {
        let mut forged = prepared.clone();
        forged.blob.records[ordinal].quantity = forged.blob.records[ordinal]
            .quantity
            .checked_add(1)
            .expect("forged quantity");
        rehash_resource_archive_wrappers(&mut forged);
        assert!(
            forged
                .store_and_verify(&MemoryArchiveStore::default())
                .is_err(),
            "internally re-hashed summary at ordinal {ordinal} must still match its typed payload"
        );
    }
}

#[test]
fn archived_operation_identity_controls_exact_retry_after_target_retirement() {
    let mut value = fixture(100, 0);
    let demand_id = ResourceDemandId::new("test:demand:cold-idempotency").expect("demand");
    value
        .state
        .install_demand(demand(
            demand_id.as_str(),
            10,
            10,
            PartialFulfillmentPolicy::RejectPartial,
            &value,
            None,
        ))
        .expect("install demand");
    let request = ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
        operation_key: ResourceOperationKey::new("test:cancel:cold-idempotency")
            .expect("operation key"),
        demand: demand_id.clone(),
        expected_demand_revision: value.state.demands[&demand_id].revision,
    });
    let expected_outcome = value
        .state
        .apply_operation(&request)
        .expect("cancel demand");
    let prepared = value
        .state
        .prepare_resource_archive(value.state.terminal_archive_candidates.len(), &())
        .expect("prepare cold identity archive");
    let store = Arc::new(MemoryArchiveStore::default());
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(value.state.into_records().expect("resource record"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(41, scenario, &[&plugin]).expect("archive runtime");
    enqueue_resource_archive(&mut canwu, &prepared, store.as_ref()).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let (_, archived_state) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert!(!archived_state.demands.contains_key(&demand_id));
    assert_eq!(
        archived_resource_operation_outcome(
            &archived_state,
            store.as_ref(),
            &request.operation_key(),
        )
        .expect("authenticated cold lookup")
        .found(),
        Some(expected_outcome)
    );
    let restart_scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(archived_state.into_records().expect("archived record"));
    let mut restarted =
        canwu_api::Canwu::new_with_plugins(42, restart_scenario, &[&plugin]).expect("restart host");
    restarted.set_plugin_archive_object_provider(store);

    let command = ResourceCommandV1 {
        subject: holder(1),
        request: request.clone(),
    };
    assert!(matches!(
        restarted
            .process_command(CommandRequest::new(
                CommandRequestId::new(1),
                restarted.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    resource_command(&command).expect("command"),
                )
                .at_time(SimTime::EPOCH),
            ))
            .expect("exact cold retry"),
        CommandOutcome::Accepted { .. }
    ));

    let mut conflicting = command;
    let ResourceOperationRequestV1::CancelDemand(cancel) = &mut conflicting.request else {
        unreachable!("test request is cancellation")
    };
    cancel.expected_demand_revision = cancel
        .expected_demand_revision
        .next()
        .expect("conflicting revision");
    let conflict = restarted
        .process_command(CommandRequest::new(
            CommandRequestId::new(2),
            restarted.revision(),
            CommandEnvelope::new(
                Issuer::Actor(PersonId::new(1)),
                resource_command(&conflicting).expect("command"),
            )
            .at_time(SimTime::EPOCH),
        ))
        .expect("cold conflict is durable command evidence");
    let CommandOutcome::Rejected { rejection } = conflict else {
        panic!("conflicting cold retry was admitted");
    };
    assert_eq!(rejection.error.code, ErrorCode::IdempotencyConflict);
}

#[test]
fn terminal_demand_allocation_closure_retires_and_releases_active_capacity() {
    let mut value = fixture(100, 0);
    let demand_id = ResourceDemandId::new("test:demand:retire-closure").expect("demand");
    value
        .state
        .install_demand(demand(
            demand_id.as_str(),
            30,
            30,
            PartialFulfillmentPolicy::RejectPartial,
            &value,
            None,
        ))
        .expect("install demand");
    allocate(&mut value.state, "test:allocate:retire-closure");
    let allocation = only_leg(&value.state);
    let reservation = value.state.allocation_legs[&allocation.id]
        .reservation
        .clone();
    let demand_revision = value.state.demands[&demand_id].revision;
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::CancelDemand(
            ResourceCancelDemandRequestV1 {
                operation_key: ResourceOperationKey::new("test:cancel:retire-closure")
                    .expect("operation key"),
                demand: demand_id.clone(),
                expected_demand_revision: demand_revision,
            },
        ))
        .expect("cancel allocated demand");
    value.state.limits.max_demands = 1;
    value
        .state
        .validate()
        .expect("terminal history does not consume active demand capacity");
    let replacement_id =
        ResourceDemandId::new("test:demand:capacity-replacement").expect("replacement demand");
    value
        .state
        .install_demand(demand(
            replacement_id.as_str(),
            10,
            10,
            PartialFulfillmentPolicy::RejectPartial,
            &value,
            None,
        ))
        .expect("active capacity was released");
    let prepared = value
        .state
        .prepare_resource_archive(value.state.terminal_archive_candidates.len(), &())
        .expect("prepare terminal closure archive");
    for key in [
        ResourceTerminalRecordKeyV1::AllocationLeg(allocation.id.clone()),
        ResourceTerminalRecordKeyV1::Reservation(reservation.clone()),
        ResourceTerminalRecordKeyV1::Demand(demand_id.clone()),
    ] {
        assert!(prepared.selected.contains(&key));
    }
    let store = MemoryArchiveStore::default();
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(value.state.into_records().expect("resource record"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(43, scenario, &[&plugin]).expect("archive runtime");
    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let (_, archived) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert!(!archived.demands.contains_key(&demand_id));
    assert!(!archived.reservations.contains_key(&reservation));
    assert!(!archived.allocation_legs.contains_key(&allocation.id));
    assert!(archived.demands.contains_key(&replacement_id));
    archived
        .validate()
        .expect("bounded archived resource state");
}

#[test]
fn tracked_commands_cannot_cross_holder_targets() {
    let (mut value, leg) = transfer_fixture("authority");
    let demand_id = value.state.allocation_legs[&leg.id].demand.clone();
    let destination = value.destination.clone();
    let transfer = start_transfer(&mut value, leg, "authority", Some(destination.clone()));
    let resource = value.resource.clone();
    let unit = value.unit.clone();
    let floor = value.floor.clone();
    let account = value.account.clone();
    let account_revision = value.state.accounts[&account].revision;
    let demand_revision = value.state.demands[&demand_id].revision;
    let transfer_revision = value.state.transfers[&transfer].revision;
    let certificate = value
        .state
        .completion_leases
        .certificates
        .values()
        .next()
        .cloned()
        .expect("retained completion certificate");
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(1)),
            EntityRef::Person(PersonId::new(2)),
        ],
    )
    .with_domain_records(value.state.into_records().expect("record"));
    let mut canwu = canwu_api::Canwu::new_with_plugins(13, scenario, &[&ResourcePlugin::default()])
        .expect("runtime");

    let commands = [
        ResourceCommandV1 {
            subject: holder(1),
            request: ResourceOperationRequestV1::CreateAccount(ResourceCreateAccountRequestV1 {
                operation_key: ResourceOperationKey::new("test:create:cross-holder").expect("key"),
                account: ResourceAccount {
                    id: ResourceAccountId::new("test:account:cross-holder").expect("account"),
                    revision: ResourceRevision::INITIAL,
                    custodian: holder(2),
                    resource_revision: resource,
                    unit_revision: unit,
                    balance: 0,
                    capacity: None,
                    protected_floor_policy: None,
                    closed: false,
                    place_scope: None,
                },
            }),
        },
        ResourceCommandV1 {
            subject: holder(2),
            request: ResourceOperationRequestV1::SetProtectedFloor(
                ResourceProtectedFloorRequestV1 {
                    operation_key: ResourceOperationKey::new("test:floor:cross-holder")
                        .expect("key"),
                    account: account.clone(),
                    expected_account_revision: account_revision,
                    policy: Some(floor),
                    install: None,
                },
            ),
        },
        ResourceCommandV1 {
            subject: holder(1),
            request: ResourceOperationRequestV1::CompleteTransfer(
                ResourceTransferDispositionRequestV1 {
                    operation_key: ResourceOperationKey::new("test:transfer:accept-command-bypass")
                        .expect("key"),
                    transfer: transfer.clone(),
                    expected_transfer_revision: transfer_revision,
                    at: SimTime::EPOCH,
                    disposition: ResourceTransferDispositionV1::Accept {
                        destination,
                        expected_destination_revision: ResourceRevision::INITIAL,
                        acceptance: ResourceTransportAcceptanceV1 {
                            evidence: external_version("accept-command-bypass"),
                            execution: TransportExecutionLink {
                                execution: canwu_api::TransportExecutionId(7),
                                itinerary_revision: canwu_api::ItineraryRevisionId(7),
                                leg_execution: None,
                                handoff: None,
                                capacity_booking: None,
                            },
                            destination: value.destination.clone(),
                            quantity: 30,
                            accepted_at: SimTime::EPOCH,
                            semantic_digest: String::new(),
                        }
                        .seal()
                        .expect("acceptance"),
                    },
                    exact_transport_evidence: Some(external_version("accept-command-bypass")),
                    completion_certificate: certificate.clone(),
                },
            ),
        },
        ResourceCommandV1 {
            subject: holder(2),
            request: ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
                operation_key: ResourceOperationKey::new("test:demand:cross-holder").expect("key"),
                demand: demand_id,
                expected_demand_revision: demand_revision,
            }),
        },
        ResourceCommandV1 {
            subject: holder(2),
            request: ResourceOperationRequestV1::CompleteTransfer(
                ResourceTransferDispositionRequestV1 {
                    operation_key: ResourceOperationKey::new("test:transfer:cross-holder")
                        .expect("key"),
                    transfer,
                    expected_transfer_revision: transfer_revision,
                    at: SimTime::EPOCH,
                    disposition: ResourceTransferDispositionV1::Lose {
                        loss_id: ResourceLossId::new("test:loss:cross-holder").expect("loss"),
                        cause: EvidenceRef::DomainRecordVersion(external_version(
                            "cross-holder-loss",
                        )),
                    },
                    exact_transport_evidence: None,
                    completion_certificate: certificate,
                },
            ),
        },
    ];
    for (offset, command) in commands.into_iter().enumerate() {
        let outcome = canwu
            .process_command(CommandRequest::new(
                CommandRequestId::new(u64::try_from(offset + 1).expect("request id")),
                canwu.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(match command.subject {
                        KnowledgeHolderRef::Person(actor) => actor,
                        _ => unreachable!("test commands are person-bound"),
                    }),
                    resource_command(&command).expect("command"),
                )
                .at_time(SimTime::EPOCH),
            ))
            .expect("tracked authority rejection is durable evidence");
        let CommandOutcome::Rejected { rejection } = outcome else {
            panic!("cross-holder resource command was admitted");
        };
        assert_eq!(rejection.error.code, ErrorCode::InvalidAuthority);
    }
}

#[test]
fn canonical_allocation_ingress_is_requester_bound_and_revision_exact() {
    let mut value = fixture(100, 0);
    value
        .state
        .install_demand(demand(
            "test:demand:authorized-one",
            30,
            10,
            PartialFulfillmentPolicy::AcceptPartial,
            &value,
            None,
        ))
        .expect("first demand");
    let mut other = demand(
        "test:demand:authorized-two",
        30,
        10,
        PartialFulfillmentPolicy::AcceptPartial,
        &value,
        None,
    );
    other.requester = holder(2);
    value
        .state
        .install_demand(other.clone())
        .expect("other demand");
    let expected_state_revision = value.state.state_revision;
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(1)),
            EntityRef::Person(PersonId::new(2)),
        ],
    )
    .with_domain_records(value.state.into_records().expect("record"));
    let mut canwu = canwu_api::Canwu::new_with_plugins(19, scenario, &[&ResourcePlugin::default()])
        .expect("runtime");
    let request = ResourceAllocationRequestV1 {
        operation_key: ResourceOperationKey::new("test:allocation:authorized-one").expect("key"),
        expected_state_revision,
        at: SimTime::EPOCH,
        candidate_limit: 8,
    };
    enqueue_resource_allocation(&mut canwu, SimTime::EPOCH, &holder(1), &request)
        .expect("allocation ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("allocation boundary");
    let (_, state) = resource_state(&canwu)
        .expect("query")
        .expect("resource state");
    assert!(
        state
            .reservations
            .values()
            .any(|reservation| reservation.demand.as_str() == "test:demand:authorized-one")
    );
    assert!(
        !state
            .reservations
            .values()
            .any(|reservation| reservation.demand == other.id)
    );

    let stale = ResourceAllocationRequestV1 {
        operation_key: ResourceOperationKey::new("test:allocation:stale").expect("key"),
        expected_state_revision,
        at: SimTime::EPOCH,
        candidate_limit: 8,
    };
    enqueue_resource_allocation(&mut canwu, SimTime::EPOCH, &holder(1), &stale)
        .expect("stale allocation ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("stale allocation rejection boundary");
    let outcome =
        resource_operation_outcome(&canwu, &stale.operation_key).expect("durable stale outcome");
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
}

#[test]
fn canonical_completion_ingress_persists_holder_status_and_abort() {
    let value = fixture(10, 0);
    let request = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 2,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..lease_request(
            1,
            "test:lease:canonical-ingress",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    let acquisition = request.id.clone();
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(value.state.into_records().expect("record"));
    let plugin = ResourcePlugin::default();
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(23, scenario, &[&plugin]).expect("resource runtime");
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::Acquire(request),
    )
    .expect("acquire ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("acquire boundary");
    assert_eq!(
        resource_completion_status(&canwu, &holder(1), &acquisition)
            .expect("holder status")
            .state,
        CompletionLeaseAcquisitionStateV1::Requested
    );
    assert!(resource_completion_status(&canwu, &holder(2), &acquisition).is_err());
    let (_, state) = resource_state(&canwu)
        .expect("query")
        .expect("resource state");
    let expected_revision = state.completion_leases.acquisitions[&acquisition].revision;
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::Abort(AbortCompletionLeaseV1 {
            acquisition: acquisition.clone(),
            expected_revision,
            holder: holder(1),
        }),
    )
    .expect("abort ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("abort boundary");
    // The aborted lease is released and leaves the root; its receipt stays.
    assert!(resource_completion_status(&canwu, &holder(1), &acquisition).is_err());
    let (_, state) = resource_state(&canwu)
        .expect("query")
        .expect("resource state");
    assert!(
        !state
            .completion_leases
            .acquisitions
            .contains_key(&acquisition)
    );
    assert!(state.completion_leases.receipts.values().any(|receipt| {
        receipt.acquisition == acquisition
            && receipt.action == CompletionLeaseReceiptActionV1::Aborted
            && receipt.state == CompletionLeaseAcquisitionStateV1::Released
    }));
    let snapshot = canwu.snapshot_json().expect("snapshot");
    from_resource_snapshot_json(&snapshot, &[&plugin]).expect("completion restart");
}

#[test]
fn completion_grant_expires_without_coordinator_follow_up() {
    let value = fixture(10, 0);
    let request = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 2,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..lease_request(
            1,
            "test:lease:autonomous-expiry",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    let acquisition = request.id.clone();
    let account = value.account.clone();
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(value.state.into_records().expect("record"));
    let plugin = ResourcePlugin::default();
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(31, scenario, &[&plugin]).expect("resource runtime");
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::Acquire(request),
    )
    .expect("acquire ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("acquire boundary");
    let (_, state) = resource_state(&canwu).expect("query").expect("state");
    let grant = CompletionCapacityGrantId::new("test:grant:autonomous-expiry").expect("grant");
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
            grant_id: grant,
            acquisition: acquisition.clone(),
            expected_acquisition_revision: state.completion_leases.acquisitions[&acquisition]
                .revision,
            owner_plugin: PLUGIN_NAME.to_owned(),
            target_versions: vec![CompletionLockedTargetV1::Account {
                id: account,
                revision: ResourceRevision::INITIAL,
            }],
            current_boundary: 2,
        }),
    )
    .expect("grant ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("grant boundary");
    for _ in 0..10 {
        canwu
            .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
            .expect("autonomous expiry tick");
    }
    let (_, state) = resource_state(&canwu).expect("query").expect("state");
    // The expired lease leaves the root; its receipt records the expiry.
    assert!(
        !state
            .completion_leases
            .acquisitions
            .contains_key(&acquisition)
    );
    assert!(state.completion_leases.receipts.values().any(|receipt| {
        receipt.action == CompletionLeaseReceiptActionV1::Expired
            && receipt.state == CompletionLeaseAcquisitionStateV1::Expired
    }));
    assert_eq!(state.completion_leases.reserved_units, 0);
    assert!(state.completion_leases.target_locks.is_empty());
}

/// A fixture whose one external participant of `test.provider`, locking a
/// demand's allocation leg, is granted, prepared, and has consumed its grant,
/// with the resource `Consume` that redeems its certificate and completes
/// it (not yet applied). When `reports` is set, its recipe reserves one
/// report of its holder, on a report grant with no observation head.
fn externally_consumed_participant(
    reports: bool,
) -> (
    Fixture,
    CompletionLeaseAcquisitionId,
    ResourceOperationRequestV1,
) {
    let mut value = fixture(100, 0);
    let demand_id = ResourceDemandId::new("test:demand:external-force").expect("demand");
    value
        .state
        .install_demand(demand(
            demand_id.as_str(),
            25,
            1,
            PartialFulfillmentPolicy::AcceptPartial,
            &value,
            None,
        ))
        .expect("demand");
    allocate(&mut value.state, "test:allocate:external-force");
    let leg = only_leg(&value.state);
    let acquisition =
        CompletionLeaseAcquisitionId::new("test:lease:external-force").expect("acquisition");
    let grant_id =
        CompletionCapacityGrantId::new("test:grant:external-force-resource").expect("grant");
    let coordinator_source = external_version("test:force-runtime");
    let operation_key =
        ResourceOperationKey::new("test:consume:external-force").expect("operation");
    let resource_targets = vec![
        CompletionLockedTargetV1::Account {
            id: leg.account.clone(),
            revision: leg.account_revision,
        },
        CompletionLockedTargetV1::AllocationLeg {
            id: leg.id.clone(),
            revision: leg.revision,
        },
        CompletionLockedTargetV1::Demand {
            id: demand_id.clone(),
            revision: value.state.demands[&demand_id].revision,
        },
    ];
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: u16::from(reports),
        holders: u16::from(reports),
        bytes: 2_048,
    };
    if reports {
        value
            .state
            .install_report_grant(ResourceReportGrantV1 {
                id: ResourceReportGrantId::new("test:report-grant:external-force")
                    .expect("report grant"),
                holder: holder(1),
                scope: value.scope.clone(),
                accounts: BTreeSet::new(),
                demands: BTreeSet::new(),
                include_transfer_details: false,
                confidence_per_mille: 1_000,
                cadence_minutes: 1,
                delay_minutes: 0,
            })
            .expect("install report grant");
    }
    let envelope = EligibilityEnvelopeV1::new(
        vec![coordinator_source.clone()],
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    let grant = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test.provider".to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: operation_key.clone(),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope.digest.clone(),
                    recipe: recipe.clone(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: grant_id.clone(),
                    target_versions: resource_targets.clone(),
                    current_boundary: 1,
                },
            ),
        ))
        .expect("external grant");
    assert_eq!(grant.status, ResourceOperationStatus::Applied);
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: value.state.external_completion_participants.grants
                        [&acquisition]
                        .grant
                        .revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope.digest.clone(),
                },
            ),
        ))
        .expect("external prepare");
    let prepared = value.state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let force_grant =
        CompletionCapacityGrantId::new("test:grant:external-force-coordinator").expect("grant");
    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition: acquisition.clone(),
        acquisition_revision: ResourceRevision::new(4).expect("revision"),
        operation_key: operation_key.clone(),
        recipe_digest: recipe.digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: envelope.digest,
        prepared_grants: vec![
            (force_grant, ResourceRevision::INITIAL),
            (prepared.id.clone(), prepared.revision),
        ],
        locked_target_versions: std::iter::once(CompletionLockedTargetV1::ExternalRecord {
            version: coordinator_source.clone(),
        })
        .chain(resource_targets.iter().cloned())
        .collect(),
        activation_boundary: 3,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    )
    .expect("certificate digest");
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    certificate: certificate.clone(),
                    at: SimTime::EPOCH,
                },
            ),
        ))
        .expect("external consume grant");
    let request = ResourceOperationRequestV1::Consume(ResourceConsumptionRequestV1 {
        operation_key: operation_key.clone(),
        consumption_id: ResourceConsumptionId::new("test:consumption:external-force")
            .expect("consumption"),
        allocation: leg,
        expected_account_revision: ResourceRevision::INITIAL,
        consumer_evidence: coordinator_source,
        at: SimTime::EPOCH,
        completion_certificate: certificate,
    });
    (value, acquisition, request)
}

#[test]
fn external_coordinator_certificate_consumes_once_and_completes_resource_participant() {
    let (mut value, acquisition, request) = externally_consumed_participant(false);
    let applied = value.state.apply_operation(&request).expect("consume");
    assert_eq!(applied.status, ResourceOperationStatus::Applied);
    let duplicate = value.state.apply_operation(&request).expect("duplicate");
    assert_eq!(duplicate.id, applied.id);
    assert_eq!(duplicate.semantic_digest, applied.semantic_digest);
    assert_eq!(value.state.accounts[&value.account].balance, 75);
    assert_eq!(
        value
            .state
            .external_completion_participants
            .participant(&acquisition)
            .expect("completed participant")
            .grant
            .state,
        CompletionGrantStateV1::Completed
    );
    // The resource `Consume` completed a participant that reserved no
    // report, so its record leaves for the archive at once: it is no longer
    // live, and it became an archive candidate under a sequence taken before
    // the consumption's outcome. Before 0.28.0 it stayed in the root for
    // good and was never archived.
    let key = ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition.clone());
    let book = &value.state.external_completion_participants;
    assert!(!book.grants.contains_key(&acquisition));
    assert!(book.terminal_grants.contains_key(&acquisition));
    assert!(value.state.terminal_archive_waiting.is_empty());
    let participant_sequence = value
        .state
        .terminal_archive_candidates
        .iter()
        .find_map(|(sequence, candidate)| (candidate == &key).then_some(*sequence))
        .expect("the completed participant is an archive candidate");
    assert!(participant_sequence < applied.sequence);
    value
        .state
        .validate()
        .expect("root after the consumption completed the participant");
}

#[test]
fn external_participant_prepare_revalidates_resource_owned_targets_as_stable_rejection() {
    let mut value = fixture(10, 0);
    let acquisition =
        CompletionLeaseAcquisitionId::new("test:lease:external-stale-target").expect("lease");
    let coordinator_source = external_version("external-stale-target");
    let envelope = EligibilityEnvelopeV1::new(
        vec![coordinator_source.clone()],
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test.provider".to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: ResourceOperationKey::new(
                        "test:operation:external-stale-target",
                    )
                    .expect("operation"),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope.digest.clone(),
                    recipe: CompletionCapacityRecipeV1 {
                        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
                        mutations: 1,
                        reports_per_holder: 0,
                        holders: 0,
                        bytes: 1_024,
                    },
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: CompletionCapacityGrantId::new("test:grant:external-stale-target")
                        .expect("grant"),
                    target_versions: vec![CompletionLockedTargetV1::Account {
                        id: value.account.clone(),
                        revision: ResourceRevision::INITIAL,
                    }],
                    current_boundary: 1,
                },
            ),
        ))
        .expect("grant external participant");
    value
        .state
        .accounts
        .get_mut(&value.account)
        .expect("account")
        .revision = ResourceRevision::new(2).expect("revision");
    let expected_grant_revision = value.state.external_completion_participants.grants[&acquisition]
        .grant
        .revision;
    let outcome = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source,
                    acquisition: acquisition.clone(),
                    expected_grant_revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope.digest,
                },
            ),
        ))
        .expect("stale target is a durable participant rejection");
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    assert_eq!(
        value
            .state
            .external_completion_participants
            .participant(&acquisition)
            .expect("the rejected participant is terminal")
            .grant
            .state,
        CompletionGrantStateV1::Rejected
    );
    assert_eq!(
        value.state.external_completion_participants.reserved_units,
        0
    );
}

/// A participant whose prepare was rejected gave its units back then, so
/// releasing it gives back nothing more: with no other units in the book
/// the release is not a conservation rejection, and beside another held
/// participant it neither under-counts the book nor fails validation.
#[test]
fn releasing_a_rejected_external_participant_returns_its_units_only_once() {
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    for another_participant_held in [false, true] {
        let mut value = fixture(10, 0);
        let coordinator_source = external_version("external-rejected-release");
        let envelope = EligibilityEnvelopeV1::new(
            vec![coordinator_source.clone()],
            BTreeMap::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("envelope");
        let grant = |state: &mut ResourceState,
                     name: &str,
                     custodian: u64,
                     account: &ResourceAccountId|
         -> CompletionLeaseAcquisitionId {
            let acquisition = CompletionLeaseAcquisitionId::new(format!("test:lease:{name}"))
                .expect("acquisition");
            let outcome = state
                .apply_operation(&ResourceOperationRequestV1::Completion(
                    ResourceCompletionOperationV1::GrantExternalParticipant(
                        RequestExternalCompletionParticipantGrantV1 {
                            coordinator_plugin: "test.provider".to_owned(),
                            coordinator_source: coordinator_source.clone(),
                            coordinator_acquisition_revision: ResourceRevision::INITIAL,
                            acquisition: acquisition.clone(),
                            operation_key: ResourceOperationKey::new(format!(
                                "test:operation:{name}"
                            ))
                            .expect("operation"),
                            holder: holder(custodian),
                            operation_namespace: "test.resource".to_owned(),
                            eligibility_time: SimTime::EPOCH,
                            eligibility_envelope_digest: envelope.digest.clone(),
                            recipe: recipe.clone(),
                            policy_class: CompletionPolicyClassV1::Guaranteed,
                            grant_id: CompletionCapacityGrantId::new(format!("test:grant:{name}"))
                                .expect("grant"),
                            target_versions: vec![CompletionLockedTargetV1::Account {
                                id: account.clone(),
                                revision: ResourceRevision::INITIAL,
                            }],
                            current_boundary: 1,
                        },
                    ),
                ))
                .expect("grant external participant");
            assert_eq!(
                outcome.status,
                ResourceOperationStatus::Applied,
                "{:?}",
                outcome.rejection_reason
            );
            acquisition
        };
        let rejected = grant(&mut value.state, "external-rejected", 1, &value.account);
        if another_participant_held {
            grant(
                &mut value.state,
                "external-still-held",
                2,
                &value.destination,
            );
        }
        // The rejected participant's target moves on, so its prepare is a
        // durable rejection that gives its units back.
        value
            .state
            .accounts
            .get_mut(&value.account)
            .expect("account")
            .revision = ResourceRevision::new(2).expect("revision");
        let expected_grant_revision = value.state.external_completion_participants.grants
            [&rejected]
            .grant
            .revision;
        let prepared = value
            .state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::PrepareExternalParticipant(
                    PrepareExternalCompletionParticipantGrantV1 {
                        coordinator_source: coordinator_source.clone(),
                        acquisition: rejected.clone(),
                        expected_grant_revision,
                        current_boundary: 2,
                        eligibility_envelope_digest: envelope.digest.clone(),
                    },
                ),
            ))
            .expect("stale target is a durable participant rejection");
        assert_eq!(prepared.status, ResourceOperationStatus::Applied);
        let book = &value.state.external_completion_participants;
        let participant = book
            .participant(&rejected)
            .expect("the rejected participant is terminal")
            .clone();
        assert_eq!(participant.grant.state, CompletionGrantStateV1::Rejected);
        let reserved = book.reserved_units;
        assert!(participant.grant.reserved_units > 0);
        // Without the other participant the book holds fewer units than
        // the rejected grant; with it, enough for a second subtraction.
        assert_eq!(
            reserved >= participant.grant.reserved_units,
            another_participant_held
        );

        let released = value
            .state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::ReleaseExternalParticipant(
                    ReleaseExternalCompletionParticipantGrantV1 {
                        coordinator_source,
                        acquisition: rejected.clone(),
                        expected_grant_revision: participant.grant.revision,
                        reason: "fixture: the coordinated work was given up".to_owned(),
                    },
                ),
            ))
            .expect("releasing a rejected participant never fails the operation");
        assert_eq!(
            released.status,
            ResourceOperationStatus::Applied,
            "{:?}",
            released.rejection_reason
        );
        let book = &value.state.external_completion_participants;
        assert_eq!(book.reserved_units, reserved);
        assert_eq!(book.participant(&rejected), Some(&participant));
        value.state.validate().expect("root after the release");
    }
}

#[test]
fn completed_external_participants_reuse_pending_admission_capacity() {
    let budget = budget();
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    let target = CompletionLockedTargetV1::ExternalRecord {
        version: external_version("reusable-participant-target"),
    };
    let coordinator_source = external_version("reusable-participant-coordinator");
    let envelope_digest = digest('a');
    let mut book = ExternalCompletionParticipantBookV1::default();

    for index in 0..=MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL {
        let acquisition =
            CompletionLeaseAcquisitionId::new(format!("test:reusable-participant:{index:05}"))
                .expect("acquisition");
        let operation_key =
            ResourceOperationKey::new(format!("test:reusable-operation:{index:05}"))
                .expect("operation key");
        let grant = book
            .grant(
                &budget,
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test.provider".to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: operation_key.clone(),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope_digest.clone(),
                    recipe: recipe.clone(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: CompletionCapacityGrantId::new(format!(
                        "test:reusable-grant:{index:05}"
                    ))
                    .expect("grant ID"),
                    target_versions: vec![target.clone()],
                    current_boundary: 1,
                },
            )
            .expect("completed participants must not consume pending admission capacity");
        let prepared = book
            .prepare(PrepareExternalCompletionParticipantGrantV1 {
                coordinator_source: coordinator_source.clone(),
                acquisition: acquisition.clone(),
                expected_grant_revision: grant.grant.revision,
                current_boundary: 2,
                eligibility_envelope_digest: envelope_digest.clone(),
            })
            .expect("prepare participant");
        let mut certificate = CompletionLeaseActivationCertificateV1 {
            acquisition: acquisition.clone(),
            acquisition_revision: ResourceRevision::INITIAL,
            operation_key: operation_key.clone(),
            prepared_grants: vec![(prepared.grant.id.clone(), prepared.grant.revision)],
            locked_target_versions: vec![target.clone()],
            recipe_digest: recipe.digest().expect("recipe digest"),
            eligibility_time: SimTime::EPOCH,
            eligibility_envelope_digest: envelope_digest.clone(),
            activation_boundary: 3,
            semantic_digest: String::new(),
        };
        certificate.semantic_digest = canonical_digest(
            "canwu.resource.completion-activation-certificate.v1",
            &certificate,
        )
        .expect("certificate digest");
        book.consume(ConsumeExternalCompletionParticipantGrantV1 {
            coordinator_source: coordinator_source.clone(),
            certificate,
            at: SimTime::EPOCH,
        })
        .expect("consume participant");
        book.complete(&CompleteExternalCompletionParticipantGrantV1 {
            acquisition,
            operation_key,
        })
        .expect("complete participant");
        assert!(book.grants.is_empty());
        assert_eq!(book.reserved_units, 0);
    }

    assert_eq!(
        book.terminal_grants.len(),
        MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL + 1
    );
    book.validate(&budget)
        .expect("terminal participant history remains valid outside the pending cap");
}

/// E-50: a participant that ends without completing (released, expired, or
/// rejected) used to stay among the live participants for good, so after
/// [`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`] of them every new participant
/// was refused with `limit_exceeded`. An ended participant now leaves the
/// live participants in the operation that ends it.
#[test]
fn ended_external_participants_leave_the_pending_cap() {
    let budget = budget();
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    let target = CompletionLockedTargetV1::ExternalRecord {
        version: external_version("ended-participant-target"),
    };
    let coordinator_source = external_version("ended-participant-coordinator");
    let envelope_digest = digest('a');
    let mut book = ExternalCompletionParticipantBookV1::default();
    let mut ended_states = BTreeMap::new();

    // One more participant than the cap: the last grant is the one 0.27.0
    // refused.
    for index in 0..=MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL {
        let acquisition =
            CompletionLeaseAcquisitionId::new(format!("test:ended-participant:{index:05}"))
                .expect("acquisition");
        let grant = book
            .grant(
                &budget,
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test.provider".to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: ResourceOperationKey::new(format!(
                        "test:ended-operation:{index:05}"
                    ))
                    .expect("operation key"),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope_digest.clone(),
                    recipe: recipe.clone(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: CompletionCapacityGrantId::new(format!(
                        "test:ended-grant:{index:05}"
                    ))
                    .expect("grant ID"),
                    target_versions: vec![target.clone()],
                    current_boundary: 1,
                },
            )
            .unwrap_or_else(|error| {
                panic!("ended participants must not hold pending admission capacity: {error:?}")
            });
        // Cycle through every way a participant ends without completing.
        let prepared = index % 4 >= 2;
        let mut revision = grant.grant.revision;
        if prepared {
            revision = book
                .prepare(PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope_digest.clone(),
                })
                .expect("prepare participant")
                .grant
                .revision;
            assert_eq!(book.target_locks.len(), 1);
        }
        if index % 2 == 0 {
            let released = book
                .release(ReleaseExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: revision,
                    reason: "fixture: the coordinated work was given up".to_owned(),
                })
                .expect("release participant");
            assert_eq!(released.grant.state, CompletionGrantStateV1::Released);
            // A late release of the ended participant is still a no-op.
            assert_eq!(
                book.release(ReleaseExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: released.grant.revision,
                    reason: "fixture: released twice".to_owned(),
                })
                .expect("a repeated release changes nothing"),
                released
            );
        } else {
            let expired = book
                .expire(&ExpireExternalCompletionParticipantGrantsV1 {
                    at: SimTime::EPOCH,
                    current_boundary: 1 + PREACTIVATION_LEASE_TTL_BOUNDARIES,
                    candidate_limit: MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL,
                })
                .expect("expire participant");
            assert_eq!(expired, vec![acquisition.clone()]);
        }
        let ended = book
            .ended_without_completion(&acquisition)
            .expect("an ended participant stays readable");
        assert!(matches!(
            ended.grant.state,
            CompletionGrantStateV1::Released | CompletionGrantStateV1::Expired
        ));
        assert_eq!(book.participant(&acquisition), Some(ended));
        ended_states.insert(acquisition, ended.grant.state);
        assert!(book.grants.is_empty(), "participant {index} stayed live");
        assert!(book.expiry_due.is_empty());
        assert!(book.target_locks.is_empty());
        assert_eq!(book.reserved_units, 0);
    }

    assert_eq!(
        book.terminal_grants.len(),
        MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL + 1
    );
    assert_eq!(
        ended_states
            .values()
            .filter(|state| **state == CompletionGrantStateV1::Expired)
            .count(),
        // The odd indices of `0..=MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL` (an
        // even bound) expired.
        MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL / 2
    );
    book.validate(&budget)
        .expect("ended participant history remains valid outside the pending cap");
}

/// One external participant of the shared-lock scenarios: every one of them
/// names the same exact target under its own coordinator.
struct SharedLockParticipant {
    acquisition: CompletionLeaseAcquisitionId,
    operation_key: ResourceOperationKey,
    coordinator_source: DomainRecordVersionRef,
    grant: CompletionCapacityGrantId,
}

fn shared_lock_target() -> CompletionLockedTargetV1 {
    CompletionLockedTargetV1::ExternalRecord {
        version: external_version("shared-lock-target"),
    }
}

fn shared_lock_recipe() -> CompletionCapacityRecipeV1 {
    CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    }
}

fn shared_lock_participant(suffix: &str) -> SharedLockParticipant {
    SharedLockParticipant {
        acquisition: CompletionLeaseAcquisitionId::new(format!("test:shared-lock:{suffix}"))
            .expect("acquisition"),
        operation_key: ResourceOperationKey::new(format!("test:shared-lock-operation:{suffix}"))
            .expect("operation key"),
        coordinator_source: external_version(&format!("shared-lock-coordinator-{suffix}")),
        grant: CompletionCapacityGrantId::new(format!("test:shared-lock-grant:{suffix}"))
            .expect("grant"),
    }
}

fn grant_shared_lock_participant(
    state: &mut ResourceState,
    suffix: &str,
    current_boundary: u64,
) -> SharedLockParticipant {
    let participant = shared_lock_participant(suffix);
    let outcome = request_shared_lock_grant(state, &participant, current_boundary);
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    participant
}

fn request_shared_lock_grant(
    state: &mut ResourceState,
    participant: &SharedLockParticipant,
    current_boundary: u64,
) -> ResourceOperationOutcome {
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: "test.provider".to_owned(),
                    coordinator_source: participant.coordinator_source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: participant.acquisition.clone(),
                    operation_key: participant.operation_key.clone(),
                    holder: holder(1),
                    operation_namespace: "test.resource".to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: digest('s'),
                    recipe: shared_lock_recipe(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: participant.grant.clone(),
                    target_versions: vec![shared_lock_target()],
                    current_boundary,
                },
            ),
        ))
        .expect("grant outcome")
}

fn prepare_shared_lock_participant(
    state: &mut ResourceState,
    participant: &SharedLockParticipant,
    current_boundary: u64,
) -> ResourceOperationOutcome {
    let expected_grant_revision = state.external_completion_participants.grants
        [&participant.acquisition]
        .grant
        .revision;
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: participant.coordinator_source.clone(),
                    acquisition: participant.acquisition.clone(),
                    expected_grant_revision,
                    current_boundary,
                    eligibility_envelope_digest: digest('s'),
                },
            ),
        ))
        .expect("prepare outcome")
}

fn consume_shared_lock_participant(
    state: &mut ResourceState,
    participant: &SharedLockParticipant,
) -> ResourceOperationOutcome {
    let prepared = state.external_completion_participants.grants[&participant.acquisition]
        .grant
        .clone();
    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition: participant.acquisition.clone(),
        acquisition_revision: ResourceRevision::INITIAL,
        operation_key: participant.operation_key.clone(),
        prepared_grants: vec![(prepared.id, prepared.revision)],
        locked_target_versions: vec![shared_lock_target()],
        recipe_digest: shared_lock_recipe().digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: digest('s'),
        activation_boundary: 4,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    )
    .expect("certificate digest");
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source: participant.coordinator_source.clone(),
                    certificate,
                    at: SimTime::EPOCH,
                },
            ),
        ))
        .expect("consume outcome")
}

fn release_shared_lock_participant(
    state: &mut ResourceState,
    participant: &SharedLockParticipant,
) -> ResourceOperationOutcome {
    let expected_grant_revision = state.external_completion_participants.grants
        [&participant.acquisition]
        .grant
        .revision;
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ReleaseExternalParticipant(
                ReleaseExternalCompletionParticipantGrantV1 {
                    coordinator_source: participant.coordinator_source.clone(),
                    acquisition: participant.acquisition.clone(),
                    expected_grant_revision,
                    reason: "coordinator_abandoned".to_owned(),
                },
            ),
        ))
        .expect("release outcome")
}

/// `first` prepares and takes the shared target's lock; `second`, granted
/// on the same target, is refused at prepare and stays held.
fn shared_lock_with_refused_second(
    state: &mut ResourceState,
    first: &SharedLockParticipant,
    second: &SharedLockParticipant,
) {
    let prepared = prepare_shared_lock_participant(state, first, 3);
    assert_eq!(prepared.status, ResourceOperationStatus::Applied);
    let refused = prepare_shared_lock_participant(state, second, 3);
    assert_eq!(refused.status, ResourceOperationStatus::Rejected);
    assert!(
        refused
            .rejection_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("already completion-locked"))
    );
    assert_eq!(
        state.external_completion_participants.grants[&second.acquisition]
            .grant
            .state,
        CompletionGrantStateV1::Held
    );
    assert_eq!(
        state
            .external_completion_participants
            .target_locks
            .get(&shared_lock_target()),
        Some(&first.grant)
    );
}

/// Releasing a held participant that never took a lock leaves the lock
/// another participant holds on the same target (E-69): that participant
/// still consumes, and a third one still cannot prepare the target.
#[test]
fn releasing_a_held_external_participant_keeps_another_participants_lock() {
    let mut value = fixture(10, 0);
    let first = grant_shared_lock_participant(&mut value.state, "release-first", 1);
    let second = grant_shared_lock_participant(&mut value.state, "release-second", 1);
    let third = grant_shared_lock_participant(&mut value.state, "release-third", 1);
    shared_lock_with_refused_second(&mut value.state, &first, &second);

    let released = release_shared_lock_participant(&mut value.state, &second);
    assert_eq!(released.status, ResourceOperationStatus::Applied);
    assert_eq!(
        value
            .state
            .external_completion_participants
            .participant(&second.acquisition)
            .expect("the ended participant is terminal")
            .grant
            .state,
        CompletionGrantStateV1::Released
    );
    assert_eq!(
        value
            .state
            .external_completion_participants
            .target_locks
            .get(&shared_lock_target()),
        Some(&first.grant)
    );
    value.state.validate().expect("released participant state");

    let locked_out = prepare_shared_lock_participant(&mut value.state, &third, 3);
    assert_eq!(locked_out.status, ResourceOperationStatus::Rejected);
    assert!(
        locked_out
            .rejection_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("already completion-locked"))
    );
    let consumed = consume_shared_lock_participant(&mut value.state, &first);
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    value.state.validate().expect("consumed participant state");
}

/// A held participant that expires beside a prepared one on the same
/// target leaves the prepared one's lock (E-69).
#[test]
fn expiring_a_held_external_participant_keeps_another_participants_lock() {
    let mut value = fixture(10, 0);
    // The second participant falls due at boundary 9, the first at 11.
    let second = grant_shared_lock_participant(&mut value.state, "expiry-second", 1);
    let first = grant_shared_lock_participant(&mut value.state, "expiry-first", 3);
    shared_lock_with_refused_second(&mut value.state, &first, &second);

    let expired = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ExpireExternalParticipants(
                ExpireExternalCompletionParticipantGrantsV1 {
                    at: SimTime::EPOCH,
                    current_boundary: 1 + PREACTIVATION_LEASE_TTL_BOUNDARIES,
                    candidate_limit: 16,
                },
            ),
        ))
        .expect("expiry outcome");
    assert_eq!(expired.status, ResourceOperationStatus::Applied);
    assert_eq!(expired.quantity, 1);
    assert_eq!(
        value
            .state
            .external_completion_participants
            .participant(&second.acquisition)
            .expect("the ended participant is terminal")
            .grant
            .state,
        CompletionGrantStateV1::Expired
    );
    assert_eq!(
        value
            .state
            .external_completion_participants
            .target_locks
            .get(&shared_lock_target()),
        Some(&first.grant)
    );
    value.state.validate().expect("expired participant state");
    let consumed = consume_shared_lock_participant(&mut value.state, &first);
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
}

/// A grant id names one external participant: a second acquisition that
/// reuses a prepared participant's grant id is a recorded rejection, and
/// the prepared participant keeps its state and lock (E-69).
#[test]
fn an_external_participant_grant_id_reused_by_another_acquisition_is_refused() {
    let mut value = fixture(10, 0);
    let first = grant_shared_lock_participant(&mut value.state, "reused-id-first", 1);
    let prepared = prepare_shared_lock_participant(&mut value.state, &first, 3);
    assert_eq!(prepared.status, ResourceOperationStatus::Applied);
    let before = value.state.external_completion_participants.grants[&first.acquisition].clone();

    let reused = SharedLockParticipant {
        grant: first.grant.clone(),
        ..shared_lock_participant("reused-id-second")
    };
    let refused = request_shared_lock_grant(&mut value.state, &reused, 3);
    assert_eq!(refused.status, ResourceOperationStatus::Rejected);
    assert!(
        refused
            .rejection_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("grant id is already used"))
    );
    assert!(
        !value
            .state
            .external_completion_participants
            .grants
            .contains_key(&reused.acquisition)
    );
    assert_eq!(
        value.state.external_completion_participants.grants[&first.acquisition],
        before
    );
    assert_eq!(
        value
            .state
            .external_completion_participants
            .target_locks
            .get(&shared_lock_target()),
        Some(&first.grant)
    );
    value.state.validate().expect("refused reuse state");
    let consumed = consume_shared_lock_participant(&mut value.state, &first);
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
}

/// An ended participant's grant id may be reused: after a prepared
/// participant is released, a new acquisition granted with its id is
/// applied and prepares on the freed target. The released record stays as
/// it was, and validation resolves the lock's grant id to the live
/// participant, not the released one that shares it (E-69).
#[test]
fn a_released_external_participants_grant_id_may_be_reused() {
    let mut value = fixture(10, 0);
    // The released participant's acquisition sorts first, so a lookup by
    // grant id alone would find it before the live one.
    let ended = grant_shared_lock_participant(&mut value.state, "reuse-a-ended", 1);
    let prepared = prepare_shared_lock_participant(&mut value.state, &ended, 3);
    assert_eq!(prepared.status, ResourceOperationStatus::Applied);
    let released = release_shared_lock_participant(&mut value.state, &ended);
    assert_eq!(released.status, ResourceOperationStatus::Applied);
    let ended_record = value
        .state
        .external_completion_participants
        .participant(&ended.acquisition)
        .expect("the released participant is terminal")
        .clone();
    assert_eq!(ended_record.grant.state, CompletionGrantStateV1::Released);
    assert!(
        value
            .state
            .external_completion_participants
            .target_locks
            .is_empty()
    );

    let reused = SharedLockParticipant {
        grant: ended.grant.clone(),
        ..shared_lock_participant("reuse-b-live")
    };
    let granted = request_shared_lock_grant(&mut value.state, &reused, 3);
    assert_eq!(granted.status, ResourceOperationStatus::Applied);
    let prepared = prepare_shared_lock_participant(&mut value.state, &reused, 3);
    assert_eq!(prepared.status, ResourceOperationStatus::Applied);
    assert_eq!(
        value
            .state
            .external_completion_participants
            .participant(&ended.acquisition),
        Some(&ended_record)
    );
    assert_eq!(
        value.state.external_completion_participants.grants[&reused.acquisition]
            .grant
            .state,
        CompletionGrantStateV1::Prepared
    );
    assert_eq!(
        value
            .state
            .external_completion_participants
            .target_locks
            .get(&shared_lock_target()),
        Some(&reused.grant)
    );
    value.state.validate().expect("reused grant id state");
    let consumed = consume_shared_lock_participant(&mut value.state, &reused);
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    value
        .state
        .validate()
        .expect("consumed reused grant id state");
}

/// A prepared or consumed external participant whose exact target lock is
/// gone fails validation instead of restoring as a book that would let
/// another participant prepare its target.
#[test]
fn external_participant_book_refuses_a_prepared_or_consumed_grant_without_its_lock() {
    let budget = budget();
    let target = shared_lock_target();
    let acquisition =
        CompletionLeaseAcquisitionId::new("test:shared-lock:tamper").expect("acquisition");
    let operation_key =
        ResourceOperationKey::new("test:shared-lock-operation:tamper").expect("operation key");
    let coordinator_source = external_version("shared-lock-coordinator-tamper");
    let mut book = ExternalCompletionParticipantBookV1::default();
    let held = book
        .grant(
            &budget,
            RequestExternalCompletionParticipantGrantV1 {
                coordinator_plugin: "test.provider".to_owned(),
                coordinator_source: coordinator_source.clone(),
                coordinator_acquisition_revision: ResourceRevision::INITIAL,
                acquisition: acquisition.clone(),
                operation_key: operation_key.clone(),
                holder: holder(1),
                operation_namespace: "test.resource".to_owned(),
                eligibility_time: SimTime::EPOCH,
                eligibility_envelope_digest: digest('s'),
                recipe: shared_lock_recipe(),
                policy_class: CompletionPolicyClassV1::Guaranteed,
                grant_id: CompletionCapacityGrantId::new("test:shared-lock-grant:tamper")
                    .expect("grant"),
                target_versions: vec![target.clone()],
                current_boundary: 1,
            },
        )
        .expect("grant participant");
    let prepared = book
        .prepare(PrepareExternalCompletionParticipantGrantV1 {
            coordinator_source: coordinator_source.clone(),
            acquisition: acquisition.clone(),
            expected_grant_revision: held.grant.revision,
            current_boundary: 2,
            eligibility_envelope_digest: digest('s'),
        })
        .expect("prepare participant");
    book.validate(&budget).expect("prepared book");
    let mut unlocked = book.clone();
    unlocked.target_locks.clear();
    assert!(matches!(
        unlocked.validate(&budget),
        Err(ResourceError::InvalidDefinition(_))
    ));

    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition,
        acquisition_revision: ResourceRevision::INITIAL,
        operation_key,
        prepared_grants: vec![(prepared.grant.id.clone(), prepared.grant.revision)],
        locked_target_versions: vec![target],
        recipe_digest: shared_lock_recipe().digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: digest('s'),
        activation_boundary: 3,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    )
    .expect("certificate digest");
    book.consume(ConsumeExternalCompletionParticipantGrantV1 {
        coordinator_source,
        certificate,
        at: SimTime::EPOCH,
    })
    .expect("consume participant");
    book.validate(&budget).expect("consumed book");
    book.target_locks.clear();
    assert!(matches!(
        book.validate(&budget),
        Err(ResourceError::InvalidDefinition(_))
    ));
}

/// The internal lease book keeps the same rule: releasing a held grant on
/// a target another acquisition's prepared grant locks leaves that lock, so
/// the prepared acquisition still activates, consumes, and completes.
#[test]
fn releasing_a_held_lease_grant_keeps_another_acquisitions_lock() {
    let budget = budget();
    let target = CompletionLockedTargetV1::ExternalRecord {
        version: external_version("internal-shared-lock-target"),
    };
    let mut book = CompletionLeaseBookV1::default();
    let first = book
        .request_acquisition(
            &budget,
            lease_request(
                1,
                "test:lease:internal-shared-first",
                SimTime::EPOCH,
                CompletionPolicyClassV1::Guaranteed,
            ),
        )
        .expect("first acquisition");
    let first_grant = book
        .grant_capacity(
            &budget,
            GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("test:grant:internal-shared-first")
                    .expect("grant"),
                acquisition: first.id.clone(),
                expected_acquisition_revision: first.revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![target.clone()],
                current_boundary: 1,
            },
        )
        .expect("first grant");
    let prepared = book
        .prepare_capacity(PrepareCompletionCapacityV1 {
            acquisition: first.id.clone(),
            expected_acquisition_revision: book.acquisitions[&first.id].revision,
            grant: first_grant.id.clone(),
            expected_grant_revision: first_grant.revision,
            current_boundary: 2,
            eligibility_envelope_digest: book.acquisitions[&first.id]
                .eligibility_envelope
                .digest
                .clone(),
        })
        .expect("first prepare");
    let second = book
        .request_acquisition(
            &budget,
            lease_request(
                2,
                "test:lease:internal-shared-second",
                SimTime::EPOCH,
                CompletionPolicyClassV1::Guaranteed,
            ),
        )
        .expect("second acquisition");
    let second_grant = book
        .grant_capacity(
            &budget,
            GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("test:grant:internal-shared-second")
                    .expect("grant"),
                acquisition: second.id.clone(),
                expected_acquisition_revision: second.revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![target.clone()],
                current_boundary: 1,
            },
        )
        .expect("second grant");
    assert_eq!(second_grant.state, CompletionGrantStateV1::Held);

    book.release_capacity(&ReleaseCompletionCapacityV1 {
        acquisition: second.id.clone(),
        expected_acquisition_revision: book.acquisitions[&second.id].revision,
        grant: second_grant.id.clone(),
        expected_grant_revision: second_grant.revision,
        reason: "holder_abandoned".to_owned(),
    })
    .expect("release held grant");
    assert_eq!(
        book.grants[&second_grant.id].state,
        CompletionGrantStateV1::Released
    );
    assert_eq!(book.target_locks.get(&target), Some(&first_grant.id));
    book.validate(&budget).expect("released lease book");

    let certificate = book
        .activate_single_owner(&first.id, &prepared.id, 3)
        .expect("activate");
    book.consume_authoritative_grant(&certificate, &first_grant.id, SimTime::EPOCH, &[target])
        .expect("consume");
    book.complete_grant(&first.id, &first_grant.id)
        .expect("complete");
    assert!(book.target_locks.is_empty());
    book.validate(&budget).expect("completed lease book");
}

#[test]
fn completed_external_participant_archives_and_restores_authoritatively() {
    let mut value = fixture(10, 0);
    let acquisition = complete_external_participant(&mut value.state, "archive");
    assert!(
        !value
            .state
            .external_completion_participants
            .grants
            .contains_key(&acquisition)
    );
    assert!(
        value
            .state
            .external_completion_participants
            .terminal_grants
            .contains_key(&acquisition)
    );
    assert!(value.state.terminal_archive_candidates.values().any(|key| {
        key == &ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition.clone())
    }));
    value.state.validate().expect("completed participant state");

    let prepared = value
        .state
        .prepare_resource_archive(value.state.terminal_archive_candidates.len(), &())
        .expect("archive completed participant");
    let archived_participant = prepared
        .blob
        .records
        .iter()
        .find(|record| {
            record.key
                == ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition.clone())
        })
        .and_then(|record| match &record.payload {
            ResourceTerminalArchivePayloadV1::ExternalCompletionParticipant(participant) => {
                Some(participant)
            }
            _ => None,
        })
        .expect("archive carries the exact completed participant");
    assert_eq!(
        archived_participant.grant.state,
        CompletionGrantStateV1::Completed
    );

    let store = MemoryArchiveStore::default();
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(value.state.into_records().expect("resource record"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(34, scenario, &[&plugin]).expect("archive runtime");
    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue participant archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("participant archive boundary");
    let (_, archived_state) = resource_state(&canwu)
        .expect("resource query")
        .expect("archived resource state");
    assert!(
        archived_state
            .external_completion_participants
            .participant(&acquisition)
            .is_none()
    );
    validate_resource_archive_store(&archived_state, &store)
        .expect("completed participant archive authenticates");

    let snapshot = canwu.snapshot_json().expect("participant archive snapshot");
    let restored = from_resource_snapshot_json_with_archive_store(
        &snapshot,
        &[&plugin],
        Arc::new(store.clone()),
    )
    .expect("participant archive restore");
    let (_, restored_state) = resource_state(&restored)
        .expect("restored resource query")
        .expect("restored resource state");
    assert!(
        restored_state
            .external_completion_participants
            .participant(&acquisition)
            .is_none()
    );
    validate_resource_archive_store(&restored_state, &store)
        .expect("restored participant archive authenticates");
}

/// E-50: a participant that ends without completing (released, expired, or
/// its prepare rejected) leaves the live root for the terminal archive, like
/// a completed one, and its archived record is the exact ended participant
/// and passes the archive's closure checks for its way of ending.
#[test]
fn ended_external_participants_archive_like_completed_ones() {
    let mut value = fixture(10, 0);
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    let envelope_digest = digest('e');
    let mut ended = Vec::new();
    for (suffix, prepare, end) in [
        ("released-held", false, CompletionGrantStateV1::Released),
        ("released-prepared", true, CompletionGrantStateV1::Released),
        ("expired-held", false, CompletionGrantStateV1::Expired),
        ("expired-prepared", true, CompletionGrantStateV1::Expired),
        ("rejected-held", true, CompletionGrantStateV1::Rejected),
    ] {
        // A rejected prepare needs a resource-owned target that moves
        // between the grant and the prepare. The participant released from
        // held locks the same account (released before the rejected one is
        // granted), so its late prepare below can meet a moved target.
        let rejected = end == CompletionGrantStateV1::Rejected;
        let account_target = rejected || suffix == "released-held";
        let acquisition = CompletionLeaseAcquisitionId::new(format!("test:ended-archive:{suffix}"))
            .expect("acquisition");
        let coordinator_source = external_version(&format!("ended-archive-{suffix}"));
        value
            .state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::GrantExternalParticipant(
                    RequestExternalCompletionParticipantGrantV1 {
                        coordinator_plugin: "test.provider".to_owned(),
                        coordinator_source: coordinator_source.clone(),
                        coordinator_acquisition_revision: ResourceRevision::INITIAL,
                        acquisition: acquisition.clone(),
                        operation_key: ResourceOperationKey::new(format!(
                            "test:ended-archive-operation:{suffix}"
                        ))
                        .expect("operation key"),
                        holder: holder(1),
                        operation_namespace: "test.resource".to_owned(),
                        eligibility_time: SimTime::EPOCH,
                        eligibility_envelope_digest: envelope_digest.clone(),
                        recipe: recipe.clone(),
                        policy_class: CompletionPolicyClassV1::Guaranteed,
                        grant_id: CompletionCapacityGrantId::new(format!(
                            "test:ended-archive-grant:{suffix}"
                        ))
                        .expect("grant"),
                        target_versions: vec![if account_target {
                            CompletionLockedTargetV1::Account {
                                id: value.account.clone(),
                                revision: ResourceRevision::INITIAL,
                            }
                        } else {
                            CompletionLockedTargetV1::ExternalRecord {
                                version: coordinator_source.clone(),
                            }
                        }],
                        current_boundary: 1,
                    },
                ),
            ))
            .expect("grant external participant");
        let mut revision = value.state.external_completion_participants.grants[&acquisition]
            .grant
            .revision;
        if prepare {
            if rejected {
                value
                    .state
                    .accounts
                    .get_mut(&value.account)
                    .expect("account")
                    .revision = ResourceRevision::new(2).expect("revision");
            }
            let prepared = value
                .state
                .apply_operation(&ResourceOperationRequestV1::Completion(
                    ResourceCompletionOperationV1::PrepareExternalParticipant(
                        PrepareExternalCompletionParticipantGrantV1 {
                            coordinator_source: coordinator_source.clone(),
                            acquisition: acquisition.clone(),
                            expected_grant_revision: revision,
                            current_boundary: 2,
                            eligibility_envelope_digest: envelope_digest.clone(),
                        },
                    ),
                ))
                .expect("prepare external participant");
            assert_eq!(prepared.status, ResourceOperationStatus::Applied);
            if rejected {
                // The account moves back, so the root stays valid; the
                // rejection stands.
                value
                    .state
                    .accounts
                    .get_mut(&value.account)
                    .expect("account")
                    .revision = ResourceRevision::INITIAL;
            } else {
                revision = value.state.external_completion_participants.grants[&acquisition]
                    .grant
                    .revision;
            }
        }
        if end == CompletionGrantStateV1::Released {
            let released = value
                .state
                .apply_operation(&ResourceOperationRequestV1::Completion(
                    ResourceCompletionOperationV1::ReleaseExternalParticipant(
                        ReleaseExternalCompletionParticipantGrantV1 {
                            coordinator_source,
                            acquisition: acquisition.clone(),
                            expected_grant_revision: revision,
                            reason: "fixture: the coordinated work was given up".to_owned(),
                        },
                    ),
                ))
                .expect("release external participant");
            assert_eq!(released.status, ResourceOperationStatus::Applied);
        }
        ended.push((acquisition, end));
    }
    let expired = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ExpireExternalParticipants(
                ExpireExternalCompletionParticipantGrantsV1 {
                    at: SimTime::EPOCH,
                    current_boundary: 1 + PREACTIVATION_LEASE_TTL_BOUNDARIES,
                    candidate_limit: MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL,
                },
            ),
        ))
        .expect("expire external participants");
    assert_eq!(expired.status, ResourceOperationStatus::Applied);

    // A late prepare of a participant that was released or expired from
    // held, still hot, is the recorded version conflict 0.27.0 gave while the
    // participant stayed among the live ones, not a missing grant. The
    // refusal does not depend on whether the participant's targets still
    // attach: the released participant's account target moves first, and its
    // late prepare is refused exactly like the expired one's.
    let late_prepare = |acquisition: &CompletionLeaseAcquisitionId| {
        ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: external_version("ended-archive-late-prepare"),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: ResourceRevision::new(2).expect("revision"),
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope_digest.clone(),
                },
            ),
        )
    };
    let mut late_reasons = BTreeSet::new();
    for (acquisition, end) in ended.iter().filter(|(acquisition, end)| {
        acquisition.as_str().ends_with("-held") && *end != CompletionGrantStateV1::Rejected
    }) {
        let moved_target = *end == CompletionGrantStateV1::Released;
        if moved_target {
            value
                .state
                .accounts
                .get_mut(&value.account)
                .expect("account")
                .revision = ResourceRevision::new(2).expect("revision");
        }
        let late = value
            .state
            .apply_operation(&late_prepare(acquisition))
            .expect("a late prepare is a recorded rejection");
        assert_eq!(late.status, ResourceOperationStatus::Rejected);
        assert_eq!(late.rejection_code.as_deref(), Some("version_conflict"));
        late_reasons.insert(late.rejection_reason.clone());
        if moved_target {
            value
                .state
                .accounts
                .get_mut(&value.account)
                .expect("account")
                .revision = ResourceRevision::INITIAL;
        }
    }
    assert_eq!(
        late_reasons.len(),
        1,
        "every late prepare records one refusal: {late_reasons:?}"
    );
    // The rejected participant was ended by its one prepare, whose operation
    // key (`participant-prepare:` and the acquisition) it keeps: a different
    // late prepare is refused as a reused key before it reaches the
    // participant, as in 0.27.0.
    let (rejected, _) = ended
        .iter()
        .find(|(_, end)| *end == CompletionGrantStateV1::Rejected)
        .expect("rejected participant");
    assert!(matches!(
        value.state.apply_operation(&late_prepare(rejected)),
        Err(ResourceError::IdempotencyConflict(_))
    ));

    let book = &value.state.external_completion_participants;
    assert!(book.grants.is_empty());
    assert!(book.target_locks.is_empty());
    assert_eq!(book.reserved_units, 0);
    let mut expected = BTreeMap::new();
    for (acquisition, end) in &ended {
        let participant = book
            .ended_without_completion(acquisition)
            .expect("ended participant is terminal")
            .clone();
        assert_eq!(participant.grant.state, *end);
        let key = ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition.clone());
        assert!(
            value
                .state
                .terminal_archive_candidates
                .values()
                .any(|candidate| candidate == &key),
            "an ended participant is an archive candidate at once"
        );
        expected.insert(key, participant);
    }
    value.state.validate().expect("ended participant state");

    let prepared = value
        .state
        .prepare_resource_archive(value.state.terminal_archive_candidates.len(), &())
        .expect("archive ended participants");
    for (key, participant) in &expected {
        let archived = prepared
            .blob
            .records
            .iter()
            .find(|record| &record.key == key)
            .and_then(|record| match &record.payload {
                ResourceTerminalArchivePayloadV1::ExternalCompletionParticipant(archived) => {
                    Some(archived)
                }
                _ => None,
            })
            .expect("archive carries the exact ended participant");
        assert_eq!(archived, participant);
    }

    let store = MemoryArchiveStore::default();
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(value.state.into_records().expect("resource record"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(34, scenario, &[&plugin]).expect("archive runtime");
    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue participant archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("participant archive boundary");
    let (_, archived_state) = resource_state(&canwu)
        .expect("resource query")
        .expect("archived resource state");
    validate_resource_archive_store(&archived_state, &store)
        .expect("ended participant archive authenticates");
    for (key, participant) in &expected {
        let ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition) = key else {
            unreachable!("only participant keys are expected");
        };
        assert!(
            archived_state
                .external_completion_participants
                .participant(acquisition)
                .is_none()
        );
        let record = archived_resource_terminal_record(&archived_state, &store, key)
            .expect("archive lookup")
            .found()
            .expect("the ended participant is archived");
        assert_eq!(
            record.payload,
            ResourceTerminalArchivePayloadV1::ExternalCompletionParticipant(participant.clone())
        );
    }

    // A run whose ended participants were archived restores from its
    // snapshot and the archive store, and the restored root still finds
    // each one in the archive only.
    let snapshot = canwu
        .snapshot_json()
        .expect("ended participant archive snapshot");
    let restored = from_resource_snapshot_json_with_archive_store(
        &snapshot,
        &[&plugin],
        Arc::new(store.clone()),
    )
    .expect("ended participant archive restore");
    let (_, restored_state) = resource_state(&restored)
        .expect("restored resource query")
        .expect("restored resource state");
    validate_resource_archive_store(&restored_state, &store)
        .expect("restored ended participant archive authenticates");
    for (key, participant) in &expected {
        let ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition) = key else {
            unreachable!("only participant keys are expected");
        };
        assert!(
            restored_state
                .external_completion_participants
                .participant(acquisition)
                .is_none()
        );
        let record = archived_resource_terminal_record(&restored_state, &store, key)
            .expect("restored archive lookup")
            .found()
            .expect("the ended participant is archived after restore");
        assert_eq!(
            record.payload,
            ResourceTerminalArchivePayloadV1::ExternalCompletionParticipant(participant.clone())
        );
    }
}

#[test]
fn canonical_external_participant_ingress_requires_exact_coordinator_payload_and_replays() {
    let value = fixture(100, 0);
    let acquisition =
        CompletionLeaseAcquisitionId::new("test:lease:canonical-provider").expect("acquisition");
    let operation_key =
        ResourceOperationKey::new("test:operation:canonical-provider").expect("operation");
    let provider_source = external_version("canonical-coordinator");
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 0,
        holders: 0,
        bytes: 2_048,
    };
    let envelope = EligibilityEnvelopeV1::new(
        vec![provider_source.clone()],
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    let authoritative = CompletionLeaseAcquisitionV1 {
        id: acquisition.clone(),
        revision: ResourceRevision::INITIAL,
        operation_key: operation_key.clone(),
        holder: holder(1),
        operation_namespace: "test.resource".to_owned(),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope: envelope.clone(),
        recipe: recipe.clone(),
        recipe_digest: recipe.digest().expect("recipe digest"),
        expected_participants: BTreeSet::from(["test.provider".to_owned(), PLUGIN_NAME.to_owned()]),
        grants: BTreeMap::new(),
        policy_class: CompletionPolicyClassV1::Guaranteed,
        admitted_sequence: 1,
        fairness_round: 0,
        state: CompletionLeaseAcquisitionStateV1::Requested,
        blocker: None,
        refunded_units: 0,
    };
    let provider = DomainRecord {
        reference: provider_source.record.clone(),
        owner: "test.provider".to_owned(),
        class: DomainRecordClass::Record,
        version: provider_source.version,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({
            "completion_acquisitions": {
                acquisition.as_str(): authoritative,
            },
        }),
        references: Vec::new(),
    };
    let request = RequestExternalCompletionParticipantGrantV1 {
        coordinator_plugin: "test.provider".to_owned(),
        coordinator_source: provider_source.clone(),
        coordinator_acquisition_revision: ResourceRevision::INITIAL,
        acquisition: acquisition.clone(),
        operation_key: operation_key.clone(),
        holder: holder(1),
        operation_namespace: "test.resource".to_owned(),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: envelope.digest,
        recipe,
        policy_class: CompletionPolicyClassV1::Guaranteed,
        grant_id: CompletionCapacityGrantId::new("test:grant:canonical-provider-resource")
            .expect("grant"),
        target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
            version: provider_source,
        }],
        current_boundary: 1,
    };
    let resource_records = value.state.into_records().expect("resource record");
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records([resource_records.clone(), vec![provider.clone()]].concat());
    let plugin = ResourcePlugin::new([DomainRecordKind::new("test.provider", "execution")]);
    let provider_plugin = ProviderFixture("test.provider");
    let mut canwu = canwu_api::Canwu::new_with_plugins(31, scenario, &[&provider_plugin, &plugin])
        .expect("canonical runtime");
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::GrantExternalParticipant(request.clone()),
    )
    .expect("canonical external grant ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("canonical external grant boundary");
    let (_, state) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(
        state.external_completion_participants.grants[&acquisition]
            .grant
            .state,
        CompletionGrantStateV1::Held
    );
    let restored_scenario = Scenario::new(SimTime::EPOCH, Vec::new()).with_domain_records(
        state
            .clone()
            .into_records()
            .expect("restored resource record"),
    );
    let restarted =
        canwu_api::Canwu::new_with_plugins(33, restored_scenario, &[&ResourcePlugin::default()])
            .expect("restart");
    assert!(
        resource_state(&restarted)
            .expect("restarted query")
            .expect("restarted resource state")
            .1
            .external_completion_participants
            .grants
            .contains_key(&acquisition)
    );

    let forged_scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records([resource_records, vec![provider]].concat());
    let mut forged =
        canwu_api::Canwu::new_with_plugins(32, forged_scenario, &[&provider_plugin, &plugin])
            .expect("forged runtime");
    let mut forged_request = request;
    forged_request.holder = holder(2);
    let forged_operation = ResourceCompletionOperationV1::GrantExternalParticipant(forged_request);
    let before = resource_state(&forged)
        .expect("forged query")
        .expect("forged resource state")
        .1;
    let queued =
        enqueue_resource_completion_operation(&mut forged, SimTime::EPOCH, &forged_operation)
            .expect("forged external grant ingress queues as untrusted input");
    // The forged packet changes nothing and its boundary commits: a skip
    // event names it, and its key stays free.
    forged
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("a forged provider packet is skipped without failing its boundary");
    assert_eq!(
        resource_state(&forged)
            .expect("forged query")
            .expect("forged resource state")
            .1,
        before
    );
    let skips = forged
        .events()
        .iter()
        .filter_map(ResourceIngressSkipV1::from_event)
        .collect::<Vec<_>>();
    assert_eq!(
        skips,
        [ResourceIngressSkipV1 {
            ingress: queued.ingress_id,
            reason: ResourceIngressSkipReasonV1::FailedSettlementChecks,
            operation_key: Some(forged_operation.operation_key()),
            deferred_until: None,
        }]
    );
}

#[test]
fn forged_restore_candidate_is_rejected() {
    let mut state = ResourceState::empty(ResourceLimitsV1::canonical()).expect("state");
    rejected_operation(&mut state, "restore");
    // The outcome is a hot terminal record: it lies in a bucket of its own.
    let mut records = state.into_records().expect("record");
    let bucket = records
        .iter_mut()
        .find(|record| record.payload.get("entries").is_some())
        .expect("hot terminal bucket");
    bucket.payload["entries"][0]["payload"]["value"]["quantity"] = serde_json::json!(1);
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new()).with_domain_records(records);
    let result = canwu_api::Canwu::new_with_plugins(17, scenario, &[&ResourcePlugin::default()]);
    let error = match result {
        Ok(_) => panic!("forged resource state unexpectedly activated"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::InvalidDomainRecord);
}

// E-50, owner decision (b) (2026-11-30): no live participant reserves an
// archive slot; an ending settles on time, and the record of a participant
// that ends while the hot candidate room is full waits in
// `terminal_archive_waiting`, oldest first, until room frees.

fn queue_recipe() -> CompletionCapacityRecipeV1 {
    CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    }
}

fn queue_acquisition(suffix: &str) -> CompletionLeaseAcquisitionId {
    CompletionLeaseAcquisitionId::new(format!("test:queued-participant:{suffix}"))
        .expect("acquisition")
}

fn queue_grant_request(suffix: &str) -> ResourceOperationRequestV1 {
    let coordinator_source = external_version(&format!("queued-participant-{suffix}"));
    ResourceOperationRequestV1::Completion(ResourceCompletionOperationV1::GrantExternalParticipant(
        RequestExternalCompletionParticipantGrantV1 {
            coordinator_plugin: "test.provider".to_owned(),
            coordinator_source: coordinator_source.clone(),
            coordinator_acquisition_revision: ResourceRevision::INITIAL,
            acquisition: queue_acquisition(suffix),
            operation_key: ResourceOperationKey::new(format!("test:queued-operation:{suffix}"))
                .expect("operation key"),
            holder: holder(1),
            operation_namespace: "test.resource".to_owned(),
            eligibility_time: SimTime::EPOCH,
            eligibility_envelope_digest: digest('q'),
            recipe: queue_recipe(),
            policy_class: CompletionPolicyClassV1::Guaranteed,
            grant_id: CompletionCapacityGrantId::new(format!("test:queued-grant:{suffix}"))
                .expect("grant"),
            target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                version: coordinator_source,
            }],
            current_boundary: 1,
        },
    ))
}

/// Grants a held external participant on `state`, at boundary 1.
fn queue_grant(state: &mut ResourceState, suffix: &str) -> CompletionLeaseAcquisitionId {
    let outcome = state
        .apply_operation(&queue_grant_request(suffix))
        .expect("grant external participant");
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    queue_acquisition(suffix)
}

/// Prepares the held participant of `acquisition`, at boundary 2.
fn queue_prepare(state: &mut ResourceState, acquisition: &CompletionLeaseAcquisitionId) {
    let participant = state.external_completion_participants.grants[acquisition].clone();
    let outcome = state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: participant.coordinator_source,
                    acquisition: acquisition.clone(),
                    expected_grant_revision: participant.grant.revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: digest('q'),
                },
            ),
        ))
        .expect("prepare external participant");
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
}

/// The initial-scenario `test.provider` records whose versions the outcomes
/// and participants of `state` cite. A detached fixture never checks that a
/// coordinator's source exists, but a run that restores it does: each
/// outcome's exact evidence must still exist. Built beside the resource
/// records, they make the run hold what a real coordinator's grant read.
fn cited_provider_records(state: &ResourceState) -> Vec<DomainRecord> {
    let kind = DomainRecordKind::new("test.provider", "execution");
    let participants = &state.external_completion_participants;
    state
        .outcomes
        .values()
        .flat_map(|outcome| outcome.exact_evidence.iter())
        .chain(
            participants
                .grants
                .values()
                .chain(participants.terminal_grants.values())
                .map(|participant| &participant.coordinator_source),
        )
        .filter(|version| {
            version.record.kind == kind
                && version.established_by == DomainRecordVersionSource::InitialScenario
        })
        .map(|version| (version.record.clone(), version.version))
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .map(|(reference, version)| DomainRecord {
            reference,
            owner: "test.provider".to_owned(),
            class: DomainRecordClass::Record,
            version,
            lifecycle: DomainRecordLifecycle::Active,
            payload: serde_json::json!({}),
            references: Vec::new(),
        })
        .collect()
}

fn waiting_keys(state: &ResourceState) -> Vec<ResourceTerminalRecordKeyV1> {
    state.terminal_archive_waiting.values().cloned().collect()
}

fn participant_key(acquisition: &CompletionLeaseAcquisitionId) -> ResourceTerminalRecordKeyV1 {
    ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition.clone())
}

/// A root whose hot candidate room is full, with one participant released
/// and four (two held, two prepared) expired at one boundary while it was
/// full. Returns the root, the waiting records in ending order, and the
/// release and expiry requests that ended them.
fn full_room_with_queued_endings() -> (
    Fixture,
    Vec<ResourceTerminalRecordKeyV1>,
    [ResourceOperationRequestV1; 2],
) {
    let mut value = fixture(10, 0);
    let due: Vec<_> = (0..4)
        .map(|index| queue_grant(&mut value.state, &format!("due-{index}")))
        .collect();
    for acquisition in &due[2..] {
        queue_prepare(&mut value.state, acquisition);
    }
    let released = queue_grant(&mut value.state, "released");
    // No candidate slot is free: no local lease and no report reserves
    // room, so the hot records alone fill it.
    value.state.limits.max_archive_candidates = value.state.hot_terminal_records();
    value.state.validate().expect("a full root is a valid root");
    let candidates = value.state.terminal_archive_candidates.clone();

    // A release at the full room settles at once.
    let held = value.state.external_completion_participants.grants[&released].clone();
    let release_request = ResourceOperationRequestV1::Completion(
        ResourceCompletionOperationV1::ReleaseExternalParticipant(
            ReleaseExternalCompletionParticipantGrantV1 {
                coordinator_source: held.coordinator_source,
                acquisition: released.clone(),
                expected_grant_revision: held.grant.revision,
                reason: "fixture: the coordinated work was given up".to_owned(),
            },
        ),
    );
    let release = value
        .state
        .apply_operation(&release_request)
        .expect("a release never waits for archive room");
    assert_eq!(release.status, ResourceOperationStatus::Applied);

    // Every due participant expires on its boundary, the full room
    // notwithstanding.
    let expiry_request = ResourceOperationRequestV1::Completion(
        ResourceCompletionOperationV1::ExpireExternalParticipants(
            ExpireExternalCompletionParticipantGrantsV1 {
                at: SimTime::EPOCH,
                current_boundary: 1 + PREACTIVATION_LEASE_TTL_BOUNDARIES,
                candidate_limit: MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL,
            },
        ),
    );
    let expiry = value
        .state
        .apply_operation(&expiry_request)
        .expect("an expiry never waits for archive room");
    assert_eq!(expiry.status, ResourceOperationStatus::Applied);
    assert_eq!(expiry.quantity, 4);

    let book = &value.state.external_completion_participants;
    assert!(book.grants.is_empty());
    assert!(book.expiry_due.is_empty());
    assert!(book.target_locks.is_empty());
    assert_eq!(book.reserved_units, 0);
    for acquisition in &due {
        let ended = book
            .ended_without_completion(acquisition)
            .expect("an expired participant is found while it waits");
        assert_eq!(ended.grant.state, CompletionGrantStateV1::Expired);
        assert_eq!(book.participant(acquisition), Some(ended));
    }
    assert_eq!(
        book.ended_without_completion(&released)
            .expect("the released participant is found while it waits")
            .grant
            .state,
        CompletionGrantStateV1::Released
    );
    // Nothing became a candidate: the records, and the outcomes of the
    // operations that ended them, wait in the order the participants ended.
    assert_eq!(value.state.terminal_archive_candidates, candidates);
    let mut expected = vec![
        participant_key(&released),
        ResourceTerminalRecordKeyV1::Outcome(release.operation_key.clone()),
    ];
    expected.extend(due.iter().map(participant_key));
    expected.push(ResourceTerminalRecordKeyV1::Outcome(
        expiry.operation_key.clone(),
    ));
    assert_eq!(waiting_keys(&value.state), expected);
    for (sequence, key) in &value.state.terminal_archive_waiting {
        if let ResourceTerminalRecordKeyV1::Outcome(id) = key {
            assert_eq!(value.state.outcomes[id].sequence, *sequence);
        }
    }
    value
        .state
        .validate()
        .expect("a root with waiting records validates");
    (value, expected, [release_request, expiry_request])
}

#[test]
fn endings_at_a_full_archive_room_settle_on_time_and_their_records_wait_in_order() {
    let (mut value, expected, endings) = full_room_with_queued_endings();

    // Resending an ending's operation while its outcome waits is answered
    // by that outcome, which the root holds although it is not a candidate,
    // and changes nothing.
    let queued = value.state.clone();
    for request in &endings {
        let resent = value
            .state
            .apply_operation(request)
            .expect("a resend is answered");
        assert_eq!(
            Some(&resent),
            queued.outcomes.get(&request.operation_key()),
            "a resend returns the waiting outcome"
        );
        assert!(
            value
                .state
                .terminal_archive_waiting
                .values()
                .any(|key| key == &ResourceTerminalRecordKeyV1::Outcome(request.operation_key()))
        );
    }
    assert_eq!(value.state, queued, "a resend changes nothing");

    // A late prepare of a waiting participant is still the recorded
    // version conflict: its reader finds the waiting record. A step of a
    // granted participant needs no room, refused or late as it may be: its
    // outcome joins the queue behind the records already waiting, and the
    // two free slots take the two oldest.
    value.state.limits.max_archive_candidates += 2;
    let late = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: external_version("queued-participant-late"),
                    acquisition: queue_acquisition("released"),
                    expected_grant_revision: ResourceRevision::new(2).expect("revision"),
                    current_boundary: 2,
                    eligibility_envelope_digest: digest('q'),
                },
            ),
        ))
        .expect("a late prepare is a recorded rejection");
    assert_eq!(late.status, ResourceOperationStatus::Rejected);
    assert_eq!(late.rejection_code.as_deref(), Some("version_conflict"));
    let mut queued_keys = expected[2..].to_vec();
    queued_keys.push(ResourceTerminalRecordKeyV1::Outcome(
        late.operation_key.clone(),
    ));
    assert_eq!(waiting_keys(&value.state), queued_keys);
    assert_eq!(
        value.state.hot_terminal_records(),
        value.state.limits.max_archive_candidates
    );
    value.state.validate().expect("root after the late prepare");
}

#[test]
fn an_archive_commit_promotes_waiting_records_oldest_first_and_they_restore_and_replay() {
    let (value, expected, _) = full_room_with_queued_endings();
    let max = value.state.limits.max_archive_candidates;
    let waiting_before = value.state.terminal_archive_waiting.clone();
    // A commit of three candidates frees three slots, and its own receipt
    // takes one: two waiting records fit.
    let store = MemoryArchiveStore::default();
    let prepared = value
        .state
        .prepare_resource_archive(3, &store)
        .expect("prepare archive");
    let plugin = ResourcePlugin::default();
    let provider_plugin = ProviderFixture("test.provider");
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&provider_plugin, &plugin];
    let providers = cited_provider_records(&value.state);
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new()).with_domain_records(
        [
            value.state.into_records().expect("resource record"),
            providers,
        ]
        .concat(),
    );
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(52, scenario, &plugins).expect("queue runtime");
    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let (_, promoted) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(promoted.archive_head.archived_record_count, 3);
    assert_eq!(promoted.hot_terminal_records(), max);
    // The two oldest are candidates under the sequences they took when they
    // ended; the rest still wait, in order.
    let mut oldest = waiting_before.iter();
    for _ in 0..2 {
        let (sequence, key) = oldest.next().expect("waiting record");
        assert_eq!(
            promoted.terminal_archive_candidates.get(sequence),
            Some(key)
        );
    }
    assert_eq!(waiting_keys(&promoted), expected[2..].to_vec());
    // A promoted participant is read from its hot bucket, a waiting one from
    // the live root, as an archived one would be from the archive.
    for key in &expected {
        if let ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition) = key {
            let held = promoted
                .external_completion_participants
                .ended_without_completion(acquisition)
                .expect("the ended participant is in the root")
                .clone();
            assert_eq!(
                resource_external_completion_participant(&canwu, &store, acquisition)
                    .expect("host reader"),
                Some(held),
                "the host reads the exact ended participant"
            );
        }
    }
    promoted.validate().expect("root after promotion");
    validate_resource_archive_store(&promoted, &store).expect("archive authenticates");

    // A root holding waiting records restores from its snapshot and replays
    // from its journal to the same state.
    let snapshot = canwu.snapshot_json().expect("snapshot");
    let restored = from_resource_snapshot_json_with_archive_store(
        &snapshot,
        &plugins,
        Arc::new(store.clone()),
    )
    .expect("restore");
    let (_, restored_state) = resource_state(&restored)
        .expect("restored query")
        .expect("restored state");
    let replayed = replay_resource_from_journal_with_archive_store(
        &plugins,
        &canwu.replay_journal(),
        Arc::new(store.clone()),
    )
    .expect("replay");
    let (_, replayed_state) = resource_state(&replayed)
        .expect("replayed query")
        .expect("replayed state");
    for other in [&restored_state, &replayed_state] {
        assert_eq!(
            other.terminal_archive_waiting,
            promoted.terminal_archive_waiting
        );
        assert_eq!(
            other.terminal_archive_candidates,
            promoted.terminal_archive_candidates
        );
        assert_eq!(
            other.external_completion_participants,
            promoted.external_completion_participants
        );
        assert_eq!(other.outcomes, promoted.outcomes);
        assert_eq!(other.state_revision, promoted.state_revision);
        other
            .validate()
            .expect("restored or replayed root validates");
    }
}

/// Adds a copy of the waiting participant `template` under a new
/// acquisition to the queue of `state`, as an ending at a room the host
/// never clears would.
fn add_waiting_copy(
    state: &mut ResourceState,
    template: &ExternalCompletionParticipantGrantV1,
    index: usize,
) {
    let acquisition = queue_acquisition(&format!("copy-{index:05}"));
    let mut participant = template.clone();
    participant.grant.acquisition = acquisition.clone();
    state
        .external_completion_participants
        .terminal_grants
        .insert(acquisition.clone(), participant);
    let sequence = state.next_admitted_sequence;
    state.next_admitted_sequence += 1;
    state
        .terminal_archive_waiting
        .insert(sequence, participant_key(&acquisition));
}

fn waiting_participant_count(state: &ResourceState) -> usize {
    state
        .terminal_archive_waiting
        .values()
        .filter(|key| {
            matches!(
                key,
                ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(_)
            )
        })
        .count()
}

/// The queued root of [`full_room_with_queued_endings`] with copies of a
/// waiting participant until waiting participant records alone fill the
/// participant bound. Returns the root, the template participant, and the
/// copies made.
fn participant_bound_filled() -> (Fixture, ExternalCompletionParticipantGrantV1, usize) {
    let (mut value, _, _) = full_room_with_queued_endings();
    let template = value
        .state
        .external_completion_participants
        .ended_without_completion(&queue_acquisition("due-0"))
        .expect("waiting participant")
        .clone();
    let mut copies = 0;
    while waiting_participant_count(&value.state) < MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL {
        add_waiting_copy(&mut value.state, &template, copies);
        copies += 1;
    }
    (value, template, copies)
}

#[test]
fn a_participant_grant_waits_while_live_and_waiting_records_fill_the_participant_bound() {
    let (mut value, template, copies) = participant_bound_filled();
    value
        .state
        .validate()
        .expect("a queue at the bound validates");
    // One waiting participant past the bound fails validation loudly, as an
    // invalid root, not as a limit an operation would be skipped for.
    let mut past = value.state.clone();
    add_waiting_copy(&mut past, &template, copies);
    match past.validate() {
        Err(ResourceError::InvalidDefinition(message)) => assert!(
            message.contains("exceed the participant bound"),
            "{message}"
        ),
        other => panic!("a queue past the bound must be refused: {other:?}"),
    }

    // Give the root room for every waiting record, so only the bound, not
    // the candidate room, can hold the grant back. The receipt budget must
    // be at least the candidate budget for the limits to validate.
    value.state.limits.max_archive_candidates =
        value.state.hot_terminal_records() + value.state.terminal_archive_waiting.len() + 2;
    value.state.limits.max_archive_maintenance_receipts = value.state.limits.max_archive_candidates;
    value.state.validate().expect("the roomier limits validate");
    let before = value.state.clone();
    match value
        .state
        .apply_operation(&queue_grant_request("past-the-bound"))
    {
        Err(ResourceError::LimitExceeded(message)) => {
            assert_eq!(
                message,
                "resource external participants and their records waiting for the archive fill the participant or outcome bound; archive commits make room"
            );
        }
        other => panic!("a grant past the bound must wait for the archive: {other:?}"),
    }
    assert_eq!(value.state, before, "a skipped grant records nothing");

    // An archive commit promotes every waiting record, and the same grant
    // then settles.
    let store = MemoryArchiveStore::default();
    let prepared = value
        .state
        .prepare_resource_archive(1, &store)
        .expect("prepare archive");
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(value.state.into_records().expect("resource record"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(53, scenario, &[&plugin]).expect("bound runtime");
    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let (_, mut drained) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert!(drained.terminal_archive_waiting.is_empty());
    let granted = drained
        .apply_operation(&queue_grant_request("past-the-bound"))
        .expect("the grant settles once the archive made room");
    assert_eq!(granted.status, ResourceOperationStatus::Applied);
    drained.validate().expect("root after the grant");
}

/// When records wait but the reservations of local leases leave no slot an
/// archive commit could free, a new participant waits as reserved capacity,
/// and the detail no longer promises that an archive commit makes room.
#[test]
fn a_participant_grant_at_the_bound_beside_local_reservations_waits_as_reserved_capacity() {
    let (mut value, _, _) = participant_bound_filled();
    // An admitted local acquisition reserves its sixteen receipts, more than
    // the whole candidate budget: a commit leaves its receipt and promotes
    // nothing. The acquisition is taken with just enough room for itself
    // (its lease receipt and its outcome) and its reservation, so it
    // promotes no waiting record either.
    let full = value.state.limits.max_archive_candidates;
    value.state.limits.max_archive_candidates =
        full + 2 + usize::from(MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE);
    let request = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 2,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..lease_request(
            2,
            "test:lease:bound-reservation",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    let acquired = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(request),
        ))
        .expect("acquire");
    assert_eq!(acquired.status, ResourceOperationStatus::Applied);
    assert_eq!(
        waiting_participant_count(&value.state),
        MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL
    );
    assert_eq!(value.state.hot_terminal_records(), full + 2);
    value.state.limits.max_archive_candidates = full + 2;
    assert!(usize::from(MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE) + 2 > full + 2);
    value
        .state
        .validate()
        .expect("a root at the bound beside a local reservation");
    let before = value.state.clone();
    match value
        .state
        .apply_operation(&queue_grant_request("beside-a-reservation"))
    {
        Err(ResourceError::LimitExceeded(message)) => assert_eq!(
            message,
            "resource external participants fill the participant or outcome bound; reports must settle or local leases end before archive commits make room"
        ),
        other => panic!("the grant must wait for the local lease: {other:?}"),
    }
    assert_eq!(value.state, before, "a skipped grant records nothing");
}

/// Held participants reserve no candidate slot and no hot outcome slot:
/// work beside them needs only its own room. Before, six held participants
/// kept six candidate slots free, and before that their recipes' 96 hot
/// outcome slots (16 receipts each, which capped live participants near 512
/// at canonical limits), so this rejection, which needs one of each, was
/// skipped (`reserved_capacity`). Both budgets leave exactly one slot here.
///
/// This plain rejection stands for the old case of a full canonical
/// `ConsumeBatch` (195 candidates), which fit only while held or prepared
/// participants, the hot backlog, and 16 for each local lease stayed within
/// 61. Room is measured on the result's record counts, and a batch is never
/// reserved work, so it is measured against the same reservations as this
/// rejection: those of local leases and pending reports, to which held
/// participants now add nothing. One slot beside six held participants
/// therefore shows what 195 slots beside them would.
#[test]
fn held_external_participants_reserve_no_archive_room() {
    let mut value = fixture(10, 0);
    for index in 0..6 {
        queue_grant(&mut value.state, &format!("held-{index}"));
    }
    value.state.limits.max_archive_candidates = value.state.hot_terminal_records() + 1;
    value.state.limits.max_operation_outcomes = value.state.hot_operation_outcomes() + 1;
    value.state.validate().expect("root with one free slot");
    rejected_operation(&mut value.state, "beside-held-participants");
    assert_eq!(
        value.state.hot_terminal_records(),
        value.state.limits.max_archive_candidates
    );
    assert_eq!(
        value.state.hot_operation_outcomes(),
        value.state.limits.max_operation_outcomes
    );
    value.state.validate().expect("root after the rejection");
}

/// The certificate of the prepared queue participant `suffix`, as its
/// coordinator would issue it.
fn queue_certificate(
    state: &ResourceState,
    suffix: &str,
) -> CompletionLeaseActivationCertificateV1 {
    let acquisition = queue_acquisition(suffix);
    let prepared = state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition,
        acquisition_revision: ResourceRevision::INITIAL,
        operation_key: ResourceOperationKey::new(format!("test:queued-operation:{suffix}"))
            .expect("operation key"),
        prepared_grants: vec![(prepared.id.clone(), prepared.revision)],
        locked_target_versions: prepared.target_versions.clone(),
        recipe_digest: queue_recipe().digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: digest('q'),
        activation_boundary: 3,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    )
    .expect("certificate digest");
    certificate
}

/// A prepared participant whose coordinator activates while records wait in
/// the archive queue consumes its grant at once: the consume needs no room,
/// so it is never skipped as an archive backlog, and the participant leaves
/// the expiry index instead of expiring while the host archives.
#[test]
fn a_prepared_participant_consumes_at_once_during_a_backlog_and_does_not_expire() {
    let mut value = fixture(10, 0);
    let consumer = queue_grant(&mut value.state, "consumer");
    queue_prepare(&mut value.state, &consumer);
    let released = queue_grant(&mut value.state, "backlog");
    value.state.limits.max_archive_candidates = value.state.hot_terminal_records();
    let held = value.state.external_completion_participants.grants[&released].clone();
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ReleaseExternalParticipant(
                ReleaseExternalCompletionParticipantGrantV1 {
                    coordinator_source: held.coordinator_source,
                    acquisition: released.clone(),
                    expected_grant_revision: held.grant.revision,
                    reason: "fixture: the coordinated work was given up".to_owned(),
                },
            ),
        ))
        .expect("a release never waits for room");
    // Records wait and no slot is free: ordinary work would be skipped.
    assert_eq!(waiting_keys(&value.state).len(), 2);
    assert_eq!(
        value.state.hot_terminal_records(),
        value.state.limits.max_archive_candidates
    );
    assert!(
        value
            .state
            .external_completion_participants
            .expiry_due
            .values()
            .any(|due| due.contains(&consumer))
    );

    let participant = value.state.external_completion_participants.grants[&consumer].clone();
    let consumed = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source: participant.coordinator_source,
                    certificate: queue_certificate(&value.state, "consumer"),
                    at: SimTime::EPOCH,
                },
            ),
        ))
        .expect("a granted participant's consume never waits for room");
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    let book = &value.state.external_completion_participants;
    assert_eq!(
        book.grants[&consumer].grant.state,
        CompletionGrantStateV1::Consumed
    );
    // A consumed participant is out of the expiry index: no expiry tick can
    // take its activation while the host drains the queue.
    assert!(book.expiry_due.values().all(|due| !due.contains(&consumer)));
    assert_eq!(
        waiting_keys(&value.state).last(),
        Some(&ResourceTerminalRecordKeyV1::Outcome(
            consumed.operation_key.clone()
        ))
    );
    assert_eq!(
        value.state.hot_terminal_records(),
        value.state.limits.max_archive_candidates
    );
    value
        .state
        .validate()
        .expect("root with the consume's outcome waiting");
}

/// The provider record and the grant request of an external participant
/// `suffix` that the `test.provider` coordinator sends through ingress.
fn provider_participant(
    suffix: &str,
) -> (DomainRecord, RequestExternalCompletionParticipantGrantV1) {
    let acquisition = CompletionLeaseAcquisitionId::new(format!("test:lease:provider-{suffix}"))
        .expect("acquisition");
    let operation_key =
        ResourceOperationKey::new(format!("test:operation:provider-{suffix}")).expect("operation");
    let provider_source = external_version(&format!("provider-coordinator-{suffix}"));
    let recipe = queue_recipe();
    let envelope = EligibilityEnvelopeV1::new(
        vec![provider_source.clone()],
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("envelope");
    let authoritative = CompletionLeaseAcquisitionV1 {
        id: acquisition.clone(),
        revision: ResourceRevision::INITIAL,
        operation_key: operation_key.clone(),
        holder: holder(1),
        operation_namespace: "test.resource".to_owned(),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope: envelope.clone(),
        recipe: recipe.clone(),
        recipe_digest: recipe.digest().expect("recipe digest"),
        expected_participants: BTreeSet::from(["test.provider".to_owned(), PLUGIN_NAME.to_owned()]),
        grants: BTreeMap::new(),
        policy_class: CompletionPolicyClassV1::Guaranteed,
        admitted_sequence: 1,
        fairness_round: 0,
        state: CompletionLeaseAcquisitionStateV1::Requested,
        blocker: None,
        refunded_units: 0,
    };
    let provider = DomainRecord {
        reference: provider_source.record.clone(),
        owner: "test.provider".to_owned(),
        class: DomainRecordClass::Record,
        version: provider_source.version,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({
            "completion_acquisitions": {
                acquisition.as_str(): authoritative,
            },
        }),
        references: Vec::new(),
    };
    let request = RequestExternalCompletionParticipantGrantV1 {
        coordinator_plugin: "test.provider".to_owned(),
        coordinator_source: provider_source.clone(),
        coordinator_acquisition_revision: ResourceRevision::INITIAL,
        acquisition,
        operation_key,
        holder: holder(1),
        operation_namespace: "test.resource".to_owned(),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: envelope.digest,
        recipe,
        policy_class: CompletionPolicyClassV1::Guaranteed,
        grant_id: CompletionCapacityGrantId::new(format!("test:grant:provider-{suffix}"))
            .expect("grant"),
        target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
            version: provider_source,
        }],
        current_boundary: 1,
    };
    (provider, request)
}

/// Back-pressure through the plugin: a host's participant grant at the
/// participant bound is skipped as `archive_backlog`, with the detail of the
/// bound, records nothing, and settles when sent again after an archive
/// commit drained the queue.
#[test]
fn a_participant_grant_past_the_bound_is_skipped_through_ingress_and_settles_after_a_commit() {
    let (mut value, _, _) = participant_bound_filled();
    value.state.limits.max_archive_candidates =
        value.state.hot_terminal_records() + value.state.terminal_archive_waiting.len() + 2;
    value.state.limits.max_archive_maintenance_receipts = value.state.limits.max_archive_candidates;
    let store = MemoryArchiveStore::default();
    let prepared = value
        .state
        .prepare_resource_archive(1, &store)
        .expect("prepare archive");
    let (provider, request) = provider_participant("past-the-bound");
    let operation = ResourceCompletionOperationV1::GrantExternalParticipant(request.clone());
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new()).with_domain_records(
        [
            value.state.into_records().expect("resource record"),
            vec![provider],
        ]
        .concat(),
    );
    let plugin = ResourcePlugin::new([DomainRecordKind::new("test.provider", "execution")]);
    let provider_plugin = ProviderFixture("test.provider");
    let mut canwu = canwu_api::Canwu::new_with_plugins(54, scenario, &[&provider_plugin, &plugin])
        .expect("bound runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let (_, queued) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");

    let events = canwu.events().len();
    let receipt = enqueue_resource_completion_operation(&mut canwu, SimTime::EPOCH, &operation)
        .expect("grant ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("a skipped grant never fails its boundary");
    let skipped: Vec<_> = canwu.events()[events..]
        .iter()
        .filter_map(|event| {
            ResourceIngressSkipV1::from_event(event).map(|skip| (skip, event.summary.clone()))
        })
        .collect();
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0].0.ingress, receipt.ingress_id);
    assert_eq!(
        skipped[0].0.reason,
        ResourceIngressSkipReasonV1::ArchiveBacklog
    );
    assert_eq!(skipped[0].0.operation_key, Some(operation.operation_key()));
    assert!(
        skipped[0].1.contains(
            "fill the participant or outcome bound; archive commits that drain the queue make room"
        ),
        "{}",
        skipped[0].1
    );
    let (_, after_skip) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(after_skip, queued, "a skipped grant records nothing");

    // The host archives; the commit promotes every waiting record, and the
    // same grant, sent again, settles.
    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let (_, drained) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert!(drained.terminal_archive_waiting.is_empty());
    let events = canwu.events().len();
    enqueue_resource_completion_operation(&mut canwu, SimTime::EPOCH, &operation)
        .expect("grant ingress again");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("grant boundary");
    assert!(
        canwu.events()[events..]
            .iter()
            .all(|event| ResourceIngressSkipV1::from_event(event).is_none())
    );
    let (_, granted) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(
        granted.external_completion_participants.grants[&request.acquisition]
            .grant
            .state,
        CompletionGrantStateV1::Held
    );
}

/// Back-pressure applies at entry only: once a participant is granted, none
/// of its steps waits for room, and none takes room a local lease reserved.
/// Here that reservation is the only free room: the participant's prepare
/// applies at once and its outcome waits in the archive queue, outside the
/// lease's room, which the lease's own terminal step, its expiry, still
/// finds.
#[test]
fn a_participant_step_applies_at_once_and_leaves_the_room_a_local_lease_reserved() {
    let mut value = fixture(10, 0);
    let participant = queue_grant(&mut value.state, "beside-a-lease");
    let request = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 2,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..lease_request(
            2,
            "test:lease:reserving",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    let acquisition = request.id.clone();
    value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(request),
        ))
        .expect("acquire");
    let destination = value.destination.clone();
    let granted = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("test:grant:reserving").expect("grant"),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: value.state.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::Account {
                    id: destination.clone(),
                    revision: value.state.accounts[&destination].revision,
                }],
                current_boundary: 0,
            }),
        ))
        .expect("grant");
    assert_eq!(granted.status, ResourceOperationStatus::Applied);
    // Only the sixteen slots the local lease reserved are free.
    value.state.limits.max_archive_candidates =
        value.state.hot_terminal_records() + usize::from(MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE);
    value.state.validate().expect("root beside the reservation");

    let held = value.state.external_completion_participants.grants[&participant].clone();
    let hot = value.state.hot_terminal_records();
    let prepared = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: held.coordinator_source,
                    acquisition: participant.clone(),
                    expected_grant_revision: held.grant.revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: digest('q'),
                },
            ),
        ))
        .expect("a granted participant's prepare never waits for room");
    assert_eq!(prepared.status, ResourceOperationStatus::Applied);
    assert_eq!(
        value.state.external_completion_participants.grants[&participant]
            .grant
            .state,
        CompletionGrantStateV1::Prepared
    );
    assert_eq!(
        waiting_keys(&value.state),
        [ResourceTerminalRecordKeyV1::Outcome(
            prepared.operation_key.clone()
        )]
    );
    assert_eq!(value.state.hot_terminal_records(), hot);
    value
        .state
        .validate()
        .expect("root with the prepare's outcome waiting");

    let expired = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Expire(ExpireCompletionCapacityV1 {
                at: SimTime::EPOCH,
                current_boundary: PREACTIVATION_LEASE_TTL_BOUNDARIES,
                candidate_limit: 1,
            }),
        ))
        .expect("the lease's own expiry draws on its reservation");
    assert_eq!(expired.status, ResourceOperationStatus::Applied);
    assert!(value.state.completion_leases.expiry_due.is_empty());
    value
        .state
        .validate()
        .expect("root after the lease expired");
}

/// The completion step a coordinator sends after the resource `Consume`
/// `consume` completed the participant of `acquisition`, under the same
/// operation key, as the grain reference does.
fn completion_after(
    acquisition: &CompletionLeaseAcquisitionId,
    consume: &ResourceOperationRequestV1,
) -> ResourceCompletionOperationV1 {
    ResourceCompletionOperationV1::CompleteExternalParticipant(
        CompleteExternalCompletionParticipantGrantV1 {
            acquisition: acquisition.clone(),
            operation_key: consume.operation_key(),
        },
    )
}

/// How often the root holds `key` as a hot candidate or a waiting record.
fn record_count(state: &ResourceState, key: &ResourceTerminalRecordKeyV1) -> usize {
    state
        .terminal_archive_candidates
        .values()
        .chain(state.terminal_archive_waiting.values())
        .filter(|held| *held == key)
        .count()
}

/// A coordinator whose recipe reserves no report completes its participant
/// through the resource `Consume`, then sends `CompleteExternalParticipant`
/// under the same operation key. Only the step that ends a participant marks
/// it for the archive, so the completion is an applied no-op and the
/// participant's record is held once, whether it still waits or was already
/// promoted. Before, the completion marked it again: a waiting record was
/// queued twice and the root failed validation; a promoted one became a
/// second hot copy that failed the next attach. Once promoted, the late
/// completion is ordinary work: at a full room it is skipped and records
/// nothing, and it applies once a slot is free.
#[test]
fn a_completion_after_a_consume_that_completed_the_participant_adds_no_second_record() {
    let (value, acquisition, consume) = externally_consumed_participant(false);
    let key = participant_key(&acquisition);
    let complete = ResourceOperationRequestV1::Completion(completion_after(&acquisition, &consume));
    let hot = value.state.hot_terminal_records();
    let mut roomy = value.state.clone();
    let consumed = roomy.apply_operation(&consume).expect("consume");
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    assert!(roomy.terminal_archive_waiting.is_empty());
    assert_eq!(record_count(&roomy, &key), 1);
    // The consume's own candidates, besides its participant's record.
    let own = roomy.hot_terminal_records() - hot - 1;

    // The room holds the consume's own records and nothing more, so the
    // participant's record waits.
    let mut waiting = value.state.clone();
    waiting.limits.max_archive_candidates = hot + own;
    waiting
        .validate()
        .expect("root with room for the consume alone");
    let consumed = waiting
        .apply_operation(&consume)
        .expect("consume beside the room");
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    assert_eq!(waiting_keys(&waiting), std::slice::from_ref(&key));
    let completed = waiting
        .apply_operation(&complete)
        .expect("the completion settles");
    assert_eq!(completed.status, ResourceOperationStatus::Applied);
    assert_eq!(
        completed.result_ref,
        Some(ResourceRecordRefV1::Lease(acquisition.clone()))
    );
    assert_eq!(
        waiting_keys(&waiting),
        [
            key.clone(),
            ResourceTerminalRecordKeyV1::Outcome(complete.operation_key())
        ]
    );
    assert!(waiting.completion_report_ready.is_empty());
    waiting.validate().expect("the record waits once");
    let before = waiting.clone();
    assert_eq!(
        waiting.apply_operation(&complete).expect("resend"),
        completed,
        "a resend returns the waiting outcome"
    );
    assert_eq!(waiting, before, "a resend changes nothing");

    // The record was promoted: the late completion is ordinary work.
    roomy.limits.max_archive_candidates = roomy.hot_terminal_records();
    roomy
        .validate()
        .expect("a full root holding the hot participant");
    let before = roomy.clone();
    match roomy.apply_operation(&complete) {
        Err(ResourceError::LimitExceeded(_)) => {}
        other => panic!("a late step of a hot participant waits for room: {other:?}"),
    }
    assert_eq!(roomy, before, "a skipped step records nothing");
    roomy.limits.max_archive_candidates += 1;
    let completed = roomy
        .apply_operation(&complete)
        .expect("the completion settles once a slot is free");
    assert_eq!(completed.status, ResourceOperationStatus::Applied);
    assert!(roomy.terminal_archive_waiting.is_empty());
    assert_eq!(record_count(&roomy, &key), 1);
    assert_eq!(
        roomy.hot_terminal_records(),
        roomy.limits.max_archive_candidates
    );
    roomy.validate().expect("root after the late completion");
    // Its records persist and attach again with one hot copy.
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(roomy.into_records().expect("resource records"));
    let restarted = canwu_api::Canwu::new_with_plugins(57, scenario, &[&ResourcePlugin::default()])
        .expect("the root restores");
    let (_, restored) = resource_state(&restarted)
        .expect("restored query")
        .expect("restored state");
    assert_eq!(record_count(&restored, &key), 1);
    restored.validate().expect("restored root");
}

/// The same with a recipe that reserves a report, the report settling
/// between the two steps. While the report waits, the completion is an
/// applied no-op that leaves the report's head requirement where the
/// `Consume` set it. Once the report system gives the report up (its grant
/// has no observation head) and the participant's record joins the queue,
/// the completion still adds no second record.
#[test]
fn a_completion_after_the_reports_of_a_completing_consume_settled_adds_no_second_record() {
    let (value, acquisition, consume) = externally_consumed_participant(true);
    let key = participant_key(&acquisition);
    let complete = ResourceOperationRequestV1::Completion(completion_after(&acquisition, &consume));
    let mut state = value.state;
    let consumed = state.apply_operation(&consume).expect("consume");
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    assert!(
        state
            .completion_report_reservations
            .contains_key(&acquisition)
    );
    let required = state.completion_report_ready[&acquisition];
    assert_eq!(record_count(&state, &key), 0);

    let mut pending = state.clone();
    let completed = pending
        .apply_operation(&complete)
        .expect("completion while the report waits");
    assert_eq!(completed.status, ResourceOperationStatus::Applied);
    assert_eq!(
        pending.completion_report_ready.get(&acquisition),
        Some(&required),
        "the report's head requirement stays"
    );
    assert_eq!(record_count(&pending, &key), 0);
    pending
        .validate()
        .expect("root with the report still waiting");

    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(state.into_records().expect("resource records"));
    let mut canwu = canwu_api::Canwu::new_with_plugins(58, scenario, &[&ResourcePlugin::default()])
        .expect("report runtime");
    // The report system is event driven: a boundary without ingress never
    // runs it. An unrelated local acquisition sent through ingress wakes it
    // at minute 0, as a host's next packet would.
    let trigger = RequestCompletionLeaseV1 {
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 1,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        ..lease_request(
            1,
            "test:lease:report-settlement-trigger",
            SimTime::EPOCH,
            CompletionPolicyClassV1::Guaranteed,
        )
    };
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::Acquire(trigger),
    )
    .expect("trigger ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("report boundary");
    let (_, mut settled) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert!(settled.completion_report_reservations.is_empty());
    assert!(settled.completion_report_ready.is_empty());
    assert_eq!(record_count(&settled, &key), 1);
    let completed = settled
        .apply_operation(&complete)
        .expect("completion after the report settled");
    assert_eq!(completed.status, ResourceOperationStatus::Applied);
    assert_eq!(record_count(&settled, &key), 1);
    assert!(settled.completion_report_ready.is_empty());
    assert!(settled.completion_report_reservations.is_empty());
    settled.validate().expect("root after the late completion");
}

/// Through ingress, a late completion of a participant whose record is
/// already a hot candidate is ordinary work, which the live root and the
/// whole root decide alike: at a full room it is skipped as
/// `archive_backlog` and records nothing; sent again after an archive commit
/// made room, it applies as a no-op, and the participant stays one hot
/// candidate.
#[test]
fn a_late_completion_of_a_hot_participant_is_skipped_for_room_through_ingress_then_applies() {
    let (mut value, acquisition, consume) = externally_consumed_participant(false);
    let consumed = value.state.apply_operation(&consume).expect("consume");
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    let key = participant_key(&acquisition);
    assert_eq!(record_count(&value.state, &key), 1);
    assert!(value.state.terminal_archive_waiting.is_empty());
    value.state.limits.max_archive_candidates = value.state.hot_terminal_records();
    value.state.validate().expect("a full root");
    // A commit of the two oldest candidates frees two slots, and its own
    // receipt takes one.
    let store = MemoryArchiveStore::default();
    let prepared = value
        .state
        .prepare_resource_archive(2, &store)
        .expect("prepare archive");
    assert!(!prepared.selected.contains(&key));
    let complete = completion_after(&acquisition, &consume);
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new())
        .with_domain_records(value.state.into_records().expect("resource records"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(59, scenario, &[&plugin]).expect("full runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let (_, full) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");

    let events = canwu.events().len();
    let receipt = enqueue_resource_completion_operation(&mut canwu, SimTime::EPOCH, &complete)
        .expect("completion ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("a skipped step never fails its boundary");
    let skipped: Vec<_> = canwu.events()[events..]
        .iter()
        .filter_map(ResourceIngressSkipV1::from_event)
        .collect();
    assert_eq!(
        skipped,
        [ResourceIngressSkipV1 {
            ingress: receipt.ingress_id,
            reason: ResourceIngressSkipReasonV1::ArchiveBacklog,
            operation_key: Some(complete.operation_key()),
            deferred_until: None,
        }]
    );
    let (_, after_skip) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(after_skip, full, "a skipped step records nothing");

    enqueue_resource_archive(&mut canwu, &prepared, &store).expect("enqueue archive");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("archive boundary");
    let events = canwu.events().len();
    enqueue_resource_completion_operation(&mut canwu, SimTime::EPOCH, &complete)
        .expect("completion ingress again");
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("completion boundary");
    assert!(
        canwu.events()[events..]
            .iter()
            .all(|event| ResourceIngressSkipV1::from_event(event).is_none())
    );
    let (_, completed) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(
        completed.outcomes[&complete.operation_key()].status,
        ResourceOperationStatus::Applied
    );
    assert_eq!(record_count(&completed, &key), 1);
    assert!(completed.terminal_archive_waiting.is_empty());
    completed.validate().expect("root after the completion");
}

/// A root whose archive queue holds the outcomes of a participant's prepare
/// and consume, which never wait for room, restores from its snapshot and
/// replays from its journal to the same queue.
#[test]
fn queued_prepare_and_consume_outcomes_restore_and_replay() {
    let mut value = fixture(10, 0);
    let acquisition = queue_grant(&mut value.state, "restored");
    value.state.limits.max_archive_candidates = value.state.hot_terminal_records();
    queue_prepare(&mut value.state, &acquisition);
    let participant = value.state.external_completion_participants.grants[&acquisition].clone();
    let consumed = value
        .state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source: participant.coordinator_source,
                    certificate: queue_certificate(&value.state, "restored"),
                    at: SimTime::EPOCH,
                },
            ),
        ))
        .expect("a granted participant's consume never waits for room");
    assert_eq!(consumed.status, ResourceOperationStatus::Applied);
    let queued = waiting_keys(&value.state);
    assert_eq!(queued.len(), 2);
    assert_eq!(
        queued[1],
        ResourceTerminalRecordKeyV1::Outcome(consumed.operation_key.clone())
    );
    assert!(
        queued
            .iter()
            .all(|key| matches!(key, ResourceTerminalRecordKeyV1::Outcome(_)))
    );
    value
        .state
        .validate()
        .expect("root with queued prepare and consume outcomes");
    let expected = value.state.clone();

    let store = MemoryArchiveStore::default();
    let plugin = ResourcePlugin::default();
    let provider_plugin = ProviderFixture("test.provider");
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&provider_plugin, &plugin];
    let providers = cited_provider_records(&value.state);
    assert!(!providers.is_empty());
    let scenario = Scenario::new(SimTime::EPOCH, Vec::new()).with_domain_records(
        [
            value.state.into_records().expect("resource records"),
            providers,
        ]
        .concat(),
    );
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(60, scenario, &plugins).expect("queued runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .expect("an empty boundary");
    let (_, live) = resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let snapshot = canwu.snapshot_json().expect("snapshot");
    let restored = from_resource_snapshot_json_with_archive_store(
        &snapshot,
        &plugins,
        Arc::new(store.clone()),
    )
    .expect("restore");
    let (_, restored_state) = resource_state(&restored)
        .expect("restored query")
        .expect("restored state");
    let replayed = replay_resource_from_journal_with_archive_store(
        &plugins,
        &canwu.replay_journal(),
        Arc::new(store),
    )
    .expect("replay");
    let (_, replayed_state) = resource_state(&replayed)
        .expect("replayed query")
        .expect("replayed state");
    for other in [&live, &restored_state, &replayed_state] {
        assert_eq!(
            other.terminal_archive_waiting,
            expected.terminal_archive_waiting
        );
        assert_eq!(other.outcomes, expected.outcomes);
        assert_eq!(
            other.external_completion_participants,
            expected.external_completion_participants
        );
        assert_eq!(
            other.terminal_archive_candidates,
            expected.terminal_archive_candidates
        );
        other
            .validate()
            .expect("restored or replayed root validates");
    }
}
