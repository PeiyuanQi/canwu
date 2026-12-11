//! Gap G-125: one completion lease binds several operations of one holder,
//! in one day-open batch.
//!
//! In a plugin-owned run, the host takes one single-step batch lease for the
//! court's pool holder that binds four external inflow credits, each naming
//! the treasury as the lease found it. The holder sends all four as tracked
//! commands at one minute: three settle in one boundary at that minute, each
//! with its own outcome and receipt, and the fourth, which names a revision
//! the lease does not lock, is refused alone. A second lease for the same
//! holder at that minute is refused, as before. A non-member is refused at
//! admission. The run is restored and replayed in the middle of the batch,
//! and a `Release` of the remaining member ends the lease in both runs alike.
//!
//! Two detached fixtures show the other two acceptance points: two carts
//! from one account start under one batch lease at one minute, each debiting
//! the account, and the lease ends once both have been accepted; and on the
//! day a cart arrives, the chest it brings silver to is credited from
//! outside and takes the cart's silver at the same minute, under one batch
//! lease.
//!
//! Further detached fixtures show that a member redeems only its own targets,
//! that members settle in arrival order and a refused one leaves nothing
//! behind, that a record moved from outside makes a later member stale, that
//! a release with a cart on the road ends the lease when the cart arrives,
//! that `batch_lease_can_fit` answers as the lease's activation, what a
//! misshapen batch is refused for, that a member ending a transfer reserves
//! its demand's whole closure, and that a cart started under a batch lease
//! records only the intermediate links its member reserved.
//!
//! A plugin run shows that a batch lease holds room only for what its
//! unsettled members and its release may still write (integration fix X1):
//! with one cart of the day's lease still on the road, an overdue demand
//! expires at its instant, before the cart arrives.

#![allow(
    clippy::needless_pass_by_value,
    clippy::similar_names,
    clippy::too_many_lines
)]

use canwu_api::{
    BoundaryRequest, Canwu, CanwuError, CommandAttemptOutcome, CommandEnvelope, CommandRequest,
    CommandRequestId, DomainRecord, DomainRecordClass, DomainRecordKind, DomainRecordLifecycle,
    DomainRecordRef, DomainRecordSchema, DomainRecordType, DomainRecordVersionRef,
    DomainRecordVersionSource, DomainValueKindClass, EntityRef, Issuer, KnowledgeHolderRef,
    PayloadSchema, PersonId, PluginRegistrar, Scenario, SimDuration, SimTime, SimulationPlugin,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};

const NAMESPACE: &str = "fixture.resource";
const EVIDENCE_NAMESPACE: &str = "fixture.provider";
const PROVIDER: &str = "fixture-provider";
const POOL: u64 = 1;
const CHEST_KEEPER: u64 = 2;
const CLERK: u64 = 3;

fn holder(value: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(value))
}

fn minute(value: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::minutes(value)
}

fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}

fn account(name: &str) -> ResourceAccountId {
    ResourceAccountId::new(format!("fixture:account:{name}")).expect("account")
}

fn acquisition(suffix: &str) -> CompletionLeaseAcquisitionId {
    CompletionLeaseAcquisitionId::new(format!("fixture:lease:{suffix}")).expect("acquisition")
}

fn grant(suffix: &str) -> CompletionCapacityGrantId {
    CompletionCapacityGrantId::new(format!("fixture:grant:{suffix}")).expect("grant")
}

fn place() -> ResourceScopeId {
    ResourceScopeId::new("fixture:place:capital").expect("place scope")
}

fn evidence(id: &str) -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new(EVIDENCE_NAMESPACE, "evidence", id),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}

fn evidence_record(version: &DomainRecordVersionRef) -> DomainRecord {
    DomainRecord {
        reference: version.record.clone(),
        owner: PROVIDER.to_owned(),
        class: DomainRecordClass::Record,
        version: version.version,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({ "remittance": version.record.id }),
        references: Vec::new(),
    }
}

/// The provider's remittance records, which prove an inflow.
struct EvidenceRecord;

impl DomainRecordType for EvidenceRecord {
    type Payload = serde_json::Value;
    type Class = DomainValueKindClass;
    const NAMESPACE: &'static str = EVIDENCE_NAMESPACE;
    const NAME: &'static str = "evidence";
}

struct ProviderPlugin;

impl SimulationPlugin for ProviderPlugin {
    fn name(&self) -> &'static str {
        PROVIDER
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "0000000000000000000000000000000000000000000000000000000000000125"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::for_record::<EvidenceRecord>();
        schema.payload_schema = PayloadSchema::Any;
        registrar.register_record_schema(schema)
    }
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

/// A world with the pool's treasury of `treasury` and the keeper's chest of
/// `chest`, both at the capital.
fn world(treasury: u64, chest: u64) -> ResourceState {
    world_of(treasury, chest, false)
}

/// [`world`], with, when `clerk`, a clerk who may lease too and keeps an
/// empty vault at the capital.
fn world_of(treasury: u64, chest: u64, clerk: bool) -> ResourceState {
    let mut state = ResourceState::empty(ResourceLimitsV1::canonical()).expect("state");
    let mut partitions = vec![partition(holder(POOL)), partition(holder(CHEST_KEEPER))];
    if clerk {
        partitions.push(partition(holder(CLERK)));
    }
    state
        .install_run_budget(
            RunBudgetRevisionV1 {
                revision: ResourceRevision::INITIAL,
                total_completion_units: 2_000_000,
                shared_pending_slots: 4,
                partitions,
                semantic_digest: String::new(),
            }
            .seal()
            .expect("budget"),
        )
        .expect("install budget");
    let unit = ResourceUnitRevisionId::new("fixture:unit:tael:v1").expect("unit");
    state
        .install_unit(ResourceUnitRevision {
            id: unit.clone(),
            revision: ResourceRevision::INITIAL,
            symbol: "t".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: "0".repeat(64),
        })
        .expect("unit");
    let resource = ResourceDefinitionRevisionId::new("fixture:resource:silver:v1").expect("id");
    state
        .install_definition(ResourceDefinitionRevision {
            id: resource.clone(),
            resource: ResourceDefinitionId::new("fixture:resource:silver").expect("definition"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: unit.clone(),
            quality: ResourceQualityId::new("fixture:quality:standard").expect("quality"),
            scope: ResourceScopeId::new("fixture:scope:realm").expect("scope"),
            effective_from: SimTime::EPOCH,
            effective_until: None,
            process_suitability: BTreeSet::new(),
            semantic_digest: "1".repeat(64),
        })
        .expect("definition");
    let mut accounts = vec![("treasury", POOL, treasury), ("chest", CHEST_KEEPER, chest)];
    if clerk {
        accounts.push(("vault", CLERK, 0));
    }
    for (name, custodian, balance) in accounts {
        state
            .install_opening_account(ResourceAccount {
                id: account(name),
                revision: ResourceRevision::INITIAL,
                custodian: holder(custodian),
                resource_revision: resource.clone(),
                unit_revision: unit.clone(),
                balance,
                capacity: None,
                protected_floor_policy: None,
                closed: false,
                place_scope: Some(place()),
            })
            .expect("account");
    }
    state
}

/// The single-step lease of `lease_holder` under `suffix`, eligible at `at`,
/// locking `targets` (its exact evidence being the external records among
/// them), bound to the batch `members` or, when empty, to `binding`. A batch
/// lease reserves what `batch_lease_can_fit` answers, or the batch cap when
/// the members do not fit; a lease of one operation reserves 16.
fn lease(
    lease_holder: u64,
    suffix: &str,
    targets: &[CompletionLockedTargetV1],
    at: SimTime,
    members: Vec<CompletionBatchMemberV1>,
    binding: Option<CompletionOperationBindingV1>,
) -> ResourceCompletionOperationV1 {
    let receipts = if members.is_empty() {
        MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE
    } else {
        batch_lease_can_fit(&members).unwrap_or(MAX_BATCH_COMPLETION_RECEIPTS)
    };
    lease_reserving(
        lease_holder,
        suffix,
        targets,
        at,
        members,
        binding,
        receipts,
        0,
    )
}

/// [`lease`] of the one operation `operation_key` names, bound to `binding`.
/// A lease that is not a batch certifies its own operation key, so it
/// carries the key of the operation that redeems it.
fn single_lease(
    lease_holder: u64,
    suffix: &str,
    operation_key: &str,
    targets: &[CompletionLockedTargetV1],
    at: SimTime,
    binding: CompletionOperationBindingV1,
) -> ResourceCompletionOperationV1 {
    let mut operation = lease(lease_holder, suffix, targets, at, Vec::new(), Some(binding));
    let ResourceCompletionOperationV1::SingleStepLease(single) = &mut operation else {
        unreachable!("the fixture's leases are single-step leases");
    };
    single.lease.operation_key = key(operation_key);
    operation
}

/// [`lease`] reserving `receipts` terminal records and `reports` reports of
/// its holder.
#[allow(clippy::too_many_arguments)]
fn lease_reserving(
    lease_holder: u64,
    suffix: &str,
    targets: &[CompletionLockedTargetV1],
    at: SimTime,
    members: Vec<CompletionBatchMemberV1>,
    binding: Option<CompletionOperationBindingV1>,
    receipts: u16,
    reports: u16,
) -> ResourceCompletionOperationV1 {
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
            operation_key: key(&format!("fixture:lease-for:{suffix}")),
            holder: holder(lease_holder),
            operation_namespace: NAMESPACE.to_owned(),
            eligibility_time: at,
            eligibility_envelope: envelope,
            recipe: CompletionCapacityRecipeV1 {
                receipts,
                mutations: 2,
                reports_per_holder: reports,
                holders: reports.min(1),
                bytes: 1_024,
            },
            expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
            policy_class: CompletionPolicyClassV1::Guaranteed,
        },
        grant_id: grant(suffix),
        target_versions: targets.to_vec(),
        current_boundary: 10,
    })
}

/// The member crediting `quantity` under `name` to the account `to` (a
/// target as the lease finds it), with the evidence `name`.
fn credit_member(
    name: &str,
    quantity: u64,
    to: &CompletionLockedTargetV1,
) -> CompletionBatchMemberV1 {
    CompletionBatchMemberV1::new(
        key(&format!("fixture:inflow:{name}")),
        CompletionOperationBindingV1::new(ResourceOperationKind::Credit, quantity),
        vec![
            to.clone(),
            CompletionLockedTargetV1::ExternalRecord {
                version: evidence(name),
            },
        ],
    )
}

/// The account `name` as `state` holds it now, as a lock target.
fn account_target(state: &ResourceState, name: &str) -> CompletionLockedTargetV1 {
    CompletionLockedTargetV1::Account {
        id: account(name),
        revision: state.accounts[&account(name)].revision,
    }
}

/// Every target the members name together: what their lease locks.
fn union(members: &[CompletionBatchMemberV1]) -> Vec<CompletionLockedTargetV1> {
    members
        .iter()
        .flat_map(|member| member.targets.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// An external inflow credit of `quantity` to `to` under `name`, naming the
/// account at `revision`.
fn inflow(
    state: &ResourceState,
    name: &str,
    to: &ResourceAccountId,
    revision: ResourceRevision,
    quantity: u64,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceCreditRequestV1 {
    let target = &state.accounts[to];
    ResourceCreditRequestV1 {
        operation_key: key(&format!("fixture:inflow:{name}")),
        account: to.clone(),
        expected_account_revision: revision,
        resource_revision: target.resource_revision.clone(),
        unit_revision: target.unit_revision.clone(),
        quantity,
        source: ResourceCreditSourceV1::ExternalInflow(evidence(name)),
        at,
        completion_certificate,
    }
}

fn assert_applied(outcome: &ResourceOperationOutcome) {
    assert_eq!(
        outcome.status,
        ResourceOperationStatus::Applied,
        "{:?}",
        outcome.rejection_reason
    );
}

fn applied(state: &mut ResourceState, request: ResourceOperationRequestV1) {
    let outcome = state.apply_operation(&request).expect("operation");
    assert_applied(&outcome);
}

fn state(canwu: &Canwu) -> ResourceState {
    resource_state(canwu)
        .expect("resource query")
        .expect("resource state")
        .1
}

fn settle(canwu: &mut Canwu, at: SimTime) {
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .expect("a resource boundary never fails in this fixture");
}

fn completion(canwu: &mut Canwu, at: SimTime, operation: &ResourceCompletionOperationV1) {
    enqueue_resource_completion_operation(canwu, at, operation).expect("completion ingress");
    settle(canwu, at);
}

fn enqueue_command(
    canwu: &mut Canwu,
    request_id: u64,
    at: SimTime,
    request: ResourceOperationRequestV1,
) {
    enqueue_command_ahead(canwu, request_id, 0, at, request);
}

/// [`enqueue_command`] for the command queued `ahead` commands after the
/// first one queued for the same boundary: each command admitted before it
/// in that boundary advances the simulation revision once, so it expects
/// the revision those leave.
fn enqueue_command_ahead(
    canwu: &mut Canwu,
    request_id: u64,
    ahead: u64,
    at: SimTime,
    request: ResourceOperationRequestV1,
) {
    canwu
        .enqueue_command(
            at,
            0,
            CommandRequest::new(
                CommandRequestId::new(request_id),
                canwu.revision() + ahead,
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(POOL)),
                    resource_command(&ResourceCommandV1 {
                        subject: holder(POOL),
                        request,
                    })
                    .expect("command"),
                )
                .at_time(at),
            ),
        )
        .expect("tracked command ingress");
}

/// Restores `live` and the buckets among `records`.
fn restore(records: &[DomainRecord]) -> ResourceState {
    let live = records
        .iter()
        .position(|record| record.reference.id == "resource:runtime:v1")
        .expect("live root record");
    ResourceState::from_records(
        &records[live],
        records
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != live)
            .map(|(_, record)| record),
    )
    .expect("checked restore")
}

/// A detached state saved and restored is the same state.
fn assert_round_trips(state: &ResourceState) {
    let records = state.clone().into_records().expect("resource records");
    assert_eq!(&restore(&records), state);
}

#[test]
fn the_pool_holder_books_several_credits_under_one_lease_in_one_boundary() {
    let names = ["a", "b", "c", "d"];
    let remittances: Vec<_> = names.iter().map(|name| evidence(name)).collect();
    let spare = evidence("spare");
    let resource_plugin =
        ResourcePlugin::new([DomainRecordKind::new(EVIDENCE_NAMESPACE, "evidence")]);
    let plugins: [&dyn SimulationPlugin; 2] = [&resource_plugin, &ProviderPlugin];
    let scenario = Scenario::new(
        SimTime::EPOCH,
        vec![
            EntityRef::Person(PersonId::new(POOL)),
            EntityRef::Person(PersonId::new(CHEST_KEEPER)),
        ],
    )
    .with_domain_records(
        remittances
            .iter()
            .chain([&spare])
            .map(evidence_record)
            .chain(world(10, 0).into_records().expect("resource records"))
            .collect(),
    );
    let mut canwu = Canwu::new_with_plugins(125, scenario, &plugins).expect("runtime");
    let treasury = account("treasury");

    // At the day's open the host takes one lease for the pool holder that
    // binds four inflow credits, locking the treasury and every remittance.
    let at = minute(1);
    let found = state(&canwu).accounts[&treasury].revision;
    let mut targets = vec![CompletionLockedTargetV1::Account {
        id: treasury.clone(),
        revision: found,
    }];
    targets.extend(
        remittances
            .iter()
            .map(|version| CompletionLockedTargetV1::ExternalRecord {
                version: version.clone(),
            }),
    );
    let quantities = [10, 20, 30, 5];
    let members = names
        .iter()
        .zip(quantities)
        .map(|(name, quantity)| credit_member(name, quantity, &targets[0]))
        .collect();
    completion(
        &mut canwu,
        at,
        &lease(POOL, "day", &targets, at, members, None),
    );
    let certificate = state(&canwu).completion_leases.certificates[&acquisition("day")].clone();

    // A second lease for the same holder at the same minute, on a record the
    // batch does not lock, is still refused: the batch is what lets one
    // lease serve the day.
    let spare = CompletionLockedTargetV1::ExternalRecord {
        version: evidence("spare"),
    };
    let second = lease(
        POOL,
        "second",
        &[spare],
        at,
        Vec::new(),
        Some(CompletionOperationBindingV1::new(
            ResourceOperationKind::Credit,
            10,
        )),
    );
    completion(&mut canwu, at, &second);
    let refused = &state(&canwu).outcomes[&second.operation_key()];
    assert_eq!(refused.status, ResourceOperationStatus::Rejected);
    assert!(
        refused
            .rejection_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("cooldown")),
        "{:?}",
        refused.rejection_reason
    );

    // A credit the batch does not bind is refused at admission and takes no
    // key.
    let current = state(&canwu);
    let stranger = inflow(&current, "a", &treasury, found, 10, at, certificate.clone());
    let stranger = ResourceCreditRequestV1 {
        operation_key: key("fixture:inflow:stranger"),
        ..stranger
    };
    enqueue_command(
        &mut canwu,
        1,
        at,
        ResourceOperationRequestV1::Credit(stranger),
    );
    settle(&mut canwu, at);
    let attempt = canwu
        .command_attempts()
        .last()
        .expect("attempt")
        .outcome
        .clone();
    let CommandAttemptOutcome::Rejected { error } = attempt else {
        panic!("a non-member was admitted: {attempt:?}");
    };
    assert!(
        error.message.contains("bound to another operation"),
        "{error:?}"
    );
    assert!(
        !state(&canwu)
            .outcomes
            .contains_key(&key("fixture:inflow:stranger"))
    );

    // The holder sends all four credits at the same minute. Each names the
    // treasury as the lease found it, but the fourth names a revision the
    // lease does not lock.
    let stale = found
        .next()
        .and_then(ResourceRevision::next)
        .and_then(ResourceRevision::next)
        .and_then(ResourceRevision::next)
        .and_then(ResourceRevision::next)
        .expect("revision");
    for (index, (name, quantity)) in names.iter().zip(quantities).enumerate() {
        let revision = if *name == "d" { stale } else { found };
        let request = inflow(
            &current,
            name,
            &treasury,
            revision,
            quantity,
            at,
            certificate.clone(),
        );
        enqueue_command_ahead(
            &mut canwu,
            10 + index as u64,
            index as u64,
            at,
            ResourceOperationRequestV1::Credit(request),
        );
    }
    settle(&mut canwu, at);
    for attempt in canwu.command_attempts().iter().rev().take(names.len()) {
        assert!(
            matches!(attempt.outcome, CommandAttemptOutcome::Accepted { .. }),
            "{:?}",
            attempt.outcome
        );
    }
    settle(&mut canwu, at);

    // The fourth was admitted, as its key and binding are a member's, and
    // refused at settlement, which took its key: resent with the revision
    // the lease locks, it is refused at admission as a reused key, and the
    // member can only be released.
    let corrected = inflow(
        &current,
        "d",
        &treasury,
        found,
        quantities[3],
        at,
        certificate.clone(),
    );
    enqueue_command(
        &mut canwu,
        20,
        at,
        ResourceOperationRequestV1::Credit(corrected),
    );
    settle(&mut canwu, at);
    let attempt = canwu
        .command_attempts()
        .last()
        .expect("attempt")
        .outcome
        .clone();
    let CommandAttemptOutcome::Rejected { error } = attempt else {
        panic!("a member's burned key was admitted again: {attempt:?}");
    };
    assert!(
        error.message.contains("reused with a different request"),
        "{error:?}"
    );

    // Three credits settled at that minute, each with its own outcome; the
    // fourth was refused alone.
    let booked = state(&canwu);
    for (name, quantity) in names.iter().zip(quantities).take(3) {
        let outcome = &booked.outcomes[&key(&format!("fixture:inflow:{name}"))];
        assert_applied(outcome);
        assert_eq!(outcome.kind, ResourceOperationKind::Credit);
        assert_eq!(outcome.quantity, quantity);
        assert_eq!(outcome.exact_evidence, vec![evidence(name)]);
    }
    let refused = &booked.outcomes[&key("fixture:inflow:d")];
    assert_eq!(refused.status, ResourceOperationStatus::Rejected);
    assert_eq!(booked.accounts[&treasury].balance, 70);
    assert_eq!(booked.conservation.external_inflow, 60);
    let receipts = booked
        .completion_leases
        .receipts
        .values()
        .filter(|receipt| {
            receipt.acquisition == acquisition("day")
                && receipt.action == CompletionLeaseReceiptActionV1::Completed
        })
        .count();
    assert_eq!(receipts, 3, "one completion receipt per settled member");
    // The lease is still active for the fourth member, and its lock has
    // followed the treasury to the revision the third credit left.
    let leases = &booked.completion_leases;
    assert_eq!(
        leases.acquisitions[&acquisition("day")].state,
        CompletionLeaseAcquisitionStateV1::Activated
    );
    let now = booked.accounts[&treasury].revision;
    assert_eq!(
        leases.target_locks.get(&CompletionLockedTargetV1::Account {
            id: treasury.clone(),
            revision: now,
        }),
        Some(&grant("day"))
    );
    for name in ["a", "b", "c"] {
        assert_eq!(
            leases.batch_member_state(&acquisition("day"), &key(&format!("fixture:inflow:{name}"))),
            Some(CompletionBatchMemberStateV1::Settled)
        );
    }
    assert_eq!(
        leases.batch_member_state(&acquisition("day"), &key("fixture:inflow:d")),
        None
    );
    booked.validate().expect("root in the middle of the batch");
    booked.validate_conservation().expect("conserved");

    // In the middle of the batch, a restored run and an exact replay hold the
    // same root.
    let mut restored =
        from_resource_snapshot_json(&canwu.snapshot_json().expect("snapshot"), &plugins)
            .expect("checked restore");
    assert_eq!(state(&restored), booked);
    assert_eq!(restored.checkpoint_hash(), canwu.checkpoint_hash());
    let replayed =
        replay_resource_from_journal(&plugins, &canwu.replay_journal()).expect("exact replay");
    assert_eq!(state(&replayed), booked);
    assert_eq!(replayed.checkpoint_hash(), canwu.checkpoint_hash());

    // The host releases the fourth member: the lease ends, its locks are
    // given back, and the restored run ends it alike.
    let release = ResourceCompletionOperationV1::Release(ReleaseCompletionCapacityV1 {
        acquisition: acquisition("day"),
        expected_acquisition_revision: leases.acquisitions[&acquisition("day")].revision,
        grant: grant("day"),
        expected_grant_revision: leases.grants[&grant("day")].revision,
        reason: "the fourth remittance did not arrive".to_owned(),
    });
    let at = minute(2);
    completion(&mut canwu, at, &release);
    completion(&mut restored, at, &release);
    let ended = state(&canwu);
    assert_applied(&ended.outcomes[&release.operation_key()]);
    assert!(
        ended
            .completion_leases
            .acquisitions
            .get(&acquisition("day"))
            .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released)
    );
    assert!(
        !ended
            .completion_leases
            .target_locks
            .values()
            .any(|owner| owner == &grant("day"))
    );
    assert_eq!(ended.accounts[&treasury].balance, 70);
    ended.validate().expect("root after the batch");
    assert_eq!(state(&restored), ended);
    assert_eq!(restored.checkpoint_hash(), canwu.checkpoint_hash());
    let replayed =
        replay_resource_from_journal(&plugins, &canwu.replay_journal()).expect("exact replay");
    assert_eq!(state(&replayed), ended);
    assert_eq!(replayed.checkpoint_hash(), canwu.checkpoint_hash());
}

/// A 10-tael demand on the treasury for the chest under `name`.
fn cart_demand(state: &mut ResourceState, name: &str) {
    demand_expiring(state, name, SimTime::EPOCH + SimDuration::days(10));
}

/// [`cart_demand`], expiring at `expires_at`.
fn demand_expiring(state: &mut ResourceState, name: &str, expires_at: SimTime) {
    let treasury = &state.accounts[&account("treasury")];
    let (resource, unit) = (
        treasury.resource_revision.clone(),
        treasury.unit_revision.clone(),
    );
    state
        .install_demand(ResourceDemand {
            id: ResourceDemandId::new(format!("fixture:demand:{name}")).expect("demand"),
            revision: ResourceRevision::INITIAL,
            requester: holder(POOL),
            source_policy: ResourceDemandSourcePolicyV1::ExactAccounts(vec![account("treasury")]),
            resource_revision: resource,
            unit_revision: unit,
            requested: 10,
            fulfilled: 0,
            minimum_useful: 10,
            partial_fulfillment: PartialFulfillmentPolicy::RejectPartial,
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
        })
        .expect("demand");
}

fn allocate(state: &mut ResourceState) {
    let expected_state_revision = state.state_revision;
    applied(
        state,
        ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key("fixture:allocate:all"),
            expected_state_revision,
            at: SimTime::EPOCH,
            candidate_limit: 8,
        }),
    );
}

fn leg(state: &ResourceState, name: &str) -> ResourceAllocationLeg {
    let demand = ResourceDemandId::new(format!("fixture:demand:{name}")).expect("demand");
    state
        .allocation_legs
        .values()
        .find(|leg| leg.demand == demand)
        .cloned()
        .expect("allocation")
}

fn leg_targets(leg: &ResourceAllocationLeg) -> [CompletionLockedTargetV1; 2] {
    [
        CompletionLockedTargetV1::AllocationLeg {
            id: leg.id.clone(),
            revision: leg.revision,
        },
        CompletionLockedTargetV1::Demand {
            id: leg.demand.clone(),
            revision: leg.demand_revision,
        },
    ]
}

fn transfer(name: &str) -> ResourceTransferId {
    ResourceTransferId::new(format!("fixture:transfer:{name}")).expect("transfer")
}

fn start(
    leg: &ResourceAllocationLeg,
    name: &str,
    account_revision: ResourceRevision,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    start_to(
        leg,
        name,
        account_revision,
        at,
        completion_certificate,
        "chest",
    )
}

/// [`start`], bound for the account `destination`.
fn start_to(
    leg: &ResourceAllocationLeg,
    name: &str,
    account_revision: ResourceRevision,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
    destination: &str,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::BeginTransfer(ResourceTransferStartRequestV1 {
        operation_key: key(&format!("fixture:start:{name}")),
        transfer_id: transfer(name),
        allocation: leg.into(),
        expected_account_revision: account_revision,
        destination: Some(account(destination)),
        at,
        completion_certificate,
    })
}

fn accept_local(
    name: &str,
    transfer_revision: ResourceRevision,
    chest_revision: ResourceRevision,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    accept_into(
        name,
        "chest",
        transfer_revision,
        chest_revision,
        at,
        completion_certificate,
    )
}

/// [`accept_local`] into the account `destination`.
fn accept_into(
    name: &str,
    destination: &str,
    transfer_revision: ResourceRevision,
    destination_revision: ResourceRevision,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::CompleteTransfer(ResourceTransferDispositionRequestV1 {
        operation_key: key(&format!("fixture:accept:{name}")),
        transfer: transfer(name),
        expected_transfer_revision: transfer_revision,
        at,
        disposition: ResourceTransferDispositionV1::AcceptLocal {
            destination: account(destination),
            expected_destination_revision: destination_revision,
            handover_evidence: evidence(&format!("handover-{name}")),
        },
        exact_transport_evidence: None,
        completion_certificate,
    })
}

/// The member accepting the cart `name` into the chest, both as `state`
/// holds them now, reserving the closure of every reservation the cart's
/// demand holds.
fn accept_member(state: &ResourceState, name: &str) -> CompletionBatchMemberV1 {
    let reservations = state
        .demand_closure_reservations(&transfer(name))
        .expect("the cart's demand");
    accept_member_reserving(state, name, u16::try_from(reservations).expect("few"))
}

/// [`accept_member`] reserving the closure of `reservations` reservations.
fn accept_member_reserving(
    state: &ResourceState,
    name: &str,
    reservations: u16,
) -> CompletionBatchMemberV1 {
    CompletionBatchMemberV1::new(
        key(&format!("fixture:accept:{name}")),
        CompletionOperationBindingV1::new(ResourceOperationKind::CompleteTransfer, 10)
            .with_disposition(ResourceTransferDispositionKindV1::AcceptLocal),
        vec![
            CompletionLockedTargetV1::Transfer {
                id: transfer(name),
                revision: state.transfers[&transfer(name)].revision,
            },
            account_target(state, "chest"),
            CompletionLockedTargetV1::ExternalRecord {
                version: evidence(&format!("handover-{name}")),
            },
        ],
    )
    .with_closure_reservations(reservations)
}

/// The member starting the cart `name` on its allocation, the treasury as
/// `state` holds it now.
fn start_member(state: &ResourceState, name: &str) -> CompletionBatchMemberV1 {
    let mut targets = vec![account_target(state, "treasury")];
    targets.extend(leg_targets(&leg(state, name)));
    CompletionBatchMemberV1::new(
        key(&format!("fixture:start:{name}")),
        CompletionOperationBindingV1::new(ResourceOperationKind::BeginTransfer, 10),
        targets,
    )
}

/// The keeper accepts the cart `name` into the chest at `at` under a lease of
/// its own.
fn accept_alone(state: &mut ResourceState, name: &str, at: SimTime) {
    let transfer_revision = state.transfers[&transfer(name)].revision;
    let chest_revision = state.accounts[&account("chest")].revision;
    let suffix = format!("accept-{name}");
    let targets = [
        CompletionLockedTargetV1::Transfer {
            id: transfer(name),
            revision: transfer_revision,
        },
        CompletionLockedTargetV1::Account {
            id: account("chest"),
            revision: chest_revision,
        },
        CompletionLockedTargetV1::ExternalRecord {
            version: evidence(&format!("handover-{name}")),
        },
    ];
    applied(
        state,
        ResourceOperationRequestV1::Completion(single_lease(
            CHEST_KEEPER,
            &suffix,
            &format!("fixture:accept:{name}"),
            &targets,
            at,
            CompletionOperationBindingV1::new(ResourceOperationKind::CompleteTransfer, 10)
                .with_disposition(ResourceTransferDispositionKindV1::AcceptLocal),
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition(&suffix)].clone();
    applied(
        state,
        accept_local(name, transfer_revision, chest_revision, at, certificate),
    );
}

#[test]
fn two_carts_from_one_account_each_debit_it_under_one_lease_at_one_minute() {
    let mut state = world(100, 0);
    cart_demand(&mut state, "east");
    cart_demand(&mut state, "west");
    allocate(&mut state);
    let east = leg(&state, "east");
    let west = leg(&state, "west");

    // The pool holder's one lease binds both carts' starts, locking the
    // treasury as it stands and both allocations.
    let at = minute(1);
    let found = state.accounts[&account("treasury")].revision;
    let mut targets = vec![CompletionLockedTargetV1::Account {
        id: account("treasury"),
        revision: found,
    }];
    targets.extend(leg_targets(&east));
    targets.extend(leg_targets(&west));
    let members = vec![start_member(&state, "east"), start_member(&state, "west")];
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(lease(POOL, "carts", &targets, at, members, None)),
    );
    let certificate = state.completion_leases.certificates[&acquisition("carts")].clone();

    // Both carts start at the same minute, each naming the treasury as the
    // lease found it; each debits it.
    applied(
        &mut state,
        start(&east, "east", found, at, certificate.clone()),
    );
    assert_eq!(state.accounts[&account("treasury")].balance, 90);
    assert_round_trips(&state);
    applied(&mut state, start(&west, "west", found, at, certificate));
    assert_eq!(state.accounts[&account("treasury")].balance, 80);
    for name in ["east", "west"] {
        assert_eq!(state.transfers[&transfer(name)].escrow, 10);
        assert_eq!(
            state.completion_leases.batch_member_state(
                &acquisition("carts"),
                &key(&format!("fixture:start:{name}"))
            ),
            Some(CompletionBatchMemberStateV1::TransferOpen)
        );
    }
    // With no member left to redeem, the lease keeps only what it found.
    let grant_targets = &state.completion_leases.grants[&grant("carts")].target_versions;
    assert_eq!(grant_targets.len(), targets.len());
    state.validate().expect("root with both carts on the road");
    assert_round_trips(&state);

    // The next day each cart is accepted; the lease ends with the second.
    let next_day = minute(1 + 24 * 60);
    accept_alone(&mut state, "east", next_day);
    assert_eq!(
        state.completion_leases.acquisitions[&acquisition("carts")].state,
        CompletionLeaseAcquisitionStateV1::Activated
    );
    accept_alone(&mut state, "west", next_day + SimDuration::minutes(1));
    assert!(
        state
            .completion_leases
            .acquisitions
            .get(&acquisition("carts"))
            .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released)
    );
    assert_eq!(state.accounts[&account("chest")].balance, 20);
    state.validate().expect("root after both carts");
    state.validate_conservation().expect("conserved");
    assert_round_trips(&state);
}

#[test]
fn a_chest_takes_its_silver_on_the_carts_arrival_day_beside_another_credit() {
    let mut state = world(100, 0);
    // The keeper reads one report when the arrival lease completes.
    install_report(&mut state, CHEST_KEEPER);
    cart_demand(&mut state, "cart");
    allocate(&mut state);
    let cart = leg(&state, "cart");

    // The cart leaves under a lease of its own.
    let at = minute(1);
    let treasury_revision = state.accounts[&account("treasury")].revision;
    let mut targets = vec![CompletionLockedTargetV1::Account {
        id: account("treasury"),
        revision: treasury_revision,
    }];
    targets.extend(leg_targets(&cart));
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(single_lease(
            POOL,
            "cart",
            "fixture:start:cart",
            &targets,
            at,
            CompletionOperationBindingV1::new(ResourceOperationKind::BeginTransfer, 10),
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("cart")].clone();
    applied(
        &mut state,
        start(&cart, "cart", treasury_revision, at, certificate),
    );

    // On its arrival day the keeper's one lease binds both the chest's
    // inflow from outside and the cart's acceptance, each naming the chest
    // as the lease found it.
    let arrival = minute(1 + 24 * 60);
    let chest = state.accounts[&account("chest")].revision;
    let transfer_revision = state.transfers[&transfer("cart")].revision;
    let targets = [
        CompletionLockedTargetV1::Account {
            id: account("chest"),
            revision: chest,
        },
        CompletionLockedTargetV1::Transfer {
            id: transfer("cart"),
            revision: transfer_revision,
        },
        CompletionLockedTargetV1::ExternalRecord {
            version: evidence("tax"),
        },
        CompletionLockedTargetV1::ExternalRecord {
            version: evidence("handover-cart"),
        },
    ];
    let members = vec![
        credit_member("tax", 7, &targets[0]),
        accept_member(&state, "cart"),
    ];
    assert_eq!(union(&members), {
        let mut sorted = targets.to_vec();
        sorted.sort();
        sorted
    });
    let receipts = batch_lease_can_fit(&members).expect("fits");
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(lease_reserving(
            CHEST_KEEPER,
            "arrival",
            &targets,
            arrival,
            members,
            None,
            receipts,
            1,
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("arrival")].clone();
    let credit = inflow(
        &state,
        "tax",
        &account("chest"),
        chest,
        7,
        arrival,
        certificate.clone(),
    );
    applied(&mut state, ResourceOperationRequestV1::Credit(credit));
    assert_eq!(state.accounts[&account("chest")].balance, 7);
    assert!(
        !state
            .completion_report_ready
            .contains_key(&acquisition("arrival"))
    );
    assert_round_trips(&state);

    // The cart's silver goes into the chest at the same minute, not a day
    // later: the acceptance settles against the chest as the credit left it.
    applied(
        &mut state,
        accept_local("cart", transfer_revision, chest, arrival, certificate),
    );
    assert_eq!(state.accounts[&account("chest")].balance, 17);
    assert_eq!(state.transfers[&transfer("cart")].escrow, 0);
    // The lease completed with its last member, so its report is ready.
    assert!(
        state
            .completion_report_ready
            .contains_key(&acquisition("arrival"))
    );
    for suffix in ["cart", "arrival"] {
        assert!(
            state
                .completion_leases
                .acquisitions
                .get(&acquisition(suffix))
                .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released),
            "{suffix}"
        );
    }
    assert!(
        !state
            .completion_leases
            .target_locks
            .values()
            .any(|owner| owner == &grant("arrival"))
    );
    state.validate().expect("root after the arrival");
    state.validate_conservation().expect("conserved");
    assert_round_trips(&state);
}

#[test]
fn a_release_that_completes_a_batch_lease_makes_its_report_ready() {
    let mut state = world(100, 0);
    install_report(&mut state, POOL);
    let at = minute(1);
    let treasury = account_target(&state, "treasury");
    let found = state.accounts[&account("treasury")].revision;
    let members = vec![
        credit_member("a", 10, &treasury),
        credit_member("b", 20, &treasury),
    ];
    let receipts = batch_lease_can_fit(&members).expect("fits");
    assert_eq!(receipts, 2 + 2 + 2);
    let targets = union(&members);
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(lease_reserving(
            POOL, "day", &targets, at, members, None, receipts, 1,
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("day")].clone();
    let credit = inflow(
        &state,
        "a",
        &account("treasury"),
        found,
        10,
        at,
        certificate,
    );
    applied(&mut state, ResourceOperationRequestV1::Credit(credit));
    assert!(
        !state
            .completion_report_ready
            .contains_key(&acquisition("day"))
    );

    // The second remittance does not come: the release completes the lease
    // at once, with its report.
    let request = release(&state, "day");
    applied(&mut state, request);
    assert!(
        state
            .completion_report_ready
            .contains_key(&acquisition("day"))
    );
    assert!(
        !state
            .completion_leases
            .target_locks
            .values()
            .any(|owner| owner == &grant("day"))
    );
    state.validate().expect("root after the release");
    assert_round_trips(&state);
}

/// Takes the single-step batch lease `suffix` of `lease_holder` binding
/// `members` at `at`, locking what they name, and returns its certificate.
fn batch(
    state: &mut ResourceState,
    lease_holder: u64,
    suffix: &str,
    at: SimTime,
    members: Vec<CompletionBatchMemberV1>,
) -> CompletionLeaseActivationCertificateV1 {
    let targets = union(&members);
    applied(
        state,
        ResourceOperationRequestV1::Completion(lease(
            lease_holder,
            suffix,
            &targets,
            at,
            members,
            None,
        )),
    );
    state.completion_leases.certificates[&acquisition(suffix)].clone()
}

/// The recorded rejection of `request`, with its code.
fn rejected(state: &mut ResourceState, request: ResourceOperationRequestV1, code: &str) {
    let outcome = state.apply_operation(&request).expect("recorded rejection");
    assert_eq!(
        outcome.status,
        ResourceOperationStatus::Rejected,
        "{:?}",
        outcome.rejection_reason
    );
    assert_eq!(
        outcome.rejection_code.as_deref(),
        Some(code),
        "{:?}",
        outcome.rejection_reason
    );
}

/// The `Release` of the lease `suffix` as `state` holds it now.
fn release(state: &ResourceState, suffix: &str) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::Completion(ResourceCompletionOperationV1::Release(
        ReleaseCompletionCapacityV1 {
            acquisition: acquisition(suffix),
            expected_acquisition_revision: state.completion_leases.acquisitions
                [&acquisition(suffix)]
                .revision,
            grant: grant(suffix),
            expected_grant_revision: state.completion_leases.grants[&grant(suffix)].revision,
            reason: "the rest of the day's work is not coming".to_owned(),
        },
    ))
}

#[test]
fn a_member_redeems_only_its_own_account_and_evidence() {
    let mut state = world(100, 0);
    let at = minute(1);
    let treasury = account_target(&state, "treasury");
    let chest = account_target(&state, "chest");
    let found = state.accounts[&account("treasury")].revision;
    let chest_found = state.accounts[&account("chest")].revision;
    let certificate = batch(
        &mut state,
        POOL,
        "own",
        at,
        vec![
            credit_member("a", 30, &treasury),
            credit_member("b", 30, &treasury),
            credit_member("c", 5, &chest),
            credit_member("d", 10, &treasury),
        ],
    );

    // One remittance cited by two credits: `b` cites `a`'s remittance. Its
    // kind and quantity are `b`'s, both are locked, but the targets are not
    // `b`'s, so it is refused, and remittance `a` is not booked twice.
    let mut citing_a = inflow(
        &state,
        "b",
        &account("treasury"),
        found,
        30,
        at,
        certificate.clone(),
    );
    citing_a.source = ResourceCreditSourceV1::ExternalInflow(evidence("a"));
    rejected(
        &mut state,
        ResourceOperationRequestV1::Credit(citing_a),
        "invalid_authority",
    );
    // A member's credit moved into another account the lease locks: `d`
    // credits the chest instead of the treasury, and is refused.
    let moved = inflow(
        &state,
        "d",
        &account("chest"),
        chest_found,
        10,
        at,
        certificate.clone(),
    );
    rejected(
        &mut state,
        ResourceOperationRequestV1::Credit(moved),
        "invalid_authority",
    );
    assert_eq!(state.accounts[&account("treasury")].balance, 100);
    assert_eq!(state.accounts[&account("chest")].balance, 0);

    // The members that name their own targets settle, each against the
    // account as the batch left it.
    for (name, to, revision, quantity) in
        [("a", "treasury", found, 30), ("c", "chest", chest_found, 5)]
    {
        let request = inflow(
            &state,
            name,
            &account(to),
            revision,
            quantity,
            at,
            certificate.clone(),
        );
        applied(&mut state, ResourceOperationRequestV1::Credit(request));
    }
    assert_eq!(state.accounts[&account("treasury")].balance, 130);
    assert_eq!(state.accounts[&account("chest")].balance, 5);
    assert_eq!(state.conservation.external_inflow, 35);
    state.validate().expect("root after the refusals");
    assert_round_trips(&state);

    // A lease that locks more than its members name is refused when taken.
    let mut extra = state.clone();
    let members = vec![credit_member("e", 1, &account_target(&extra, "chest"))];
    let mut targets = union(&members);
    targets.push(CompletionLockedTargetV1::ExternalRecord {
        version: evidence("unnamed"),
    });
    let outcome = extra
        .apply_operation(&ResourceOperationRequestV1::Completion(lease(
            CHEST_KEEPER,
            "extra",
            &targets,
            minute(2),
            members,
            None,
        )))
        .expect("recorded rejection");
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
    assert_eq!(
        outcome.rejection_code.as_deref(),
        Some("invalid_definition")
    );
}

/// The treasury's external outflow of `quantity` under `name`, naming the
/// treasury at `revision`.
fn outflow(
    name: &str,
    revision: ResourceRevision,
    quantity: u64,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::ExternalOutflow(ResourceExternalOutflowRequestV1 {
        operation_key: key(&format!("fixture:outflow:{name}")),
        account: account("treasury"),
        expected_account_revision: revision,
        quantity,
        allow_protected: false,
        authority_evidence: evidence(&format!("order-{name}")),
        at,
        completion_certificate,
    })
}

fn outflow_member(state: &ResourceState, name: &str, quantity: u64) -> CompletionBatchMemberV1 {
    CompletionBatchMemberV1::new(
        key(&format!("fixture:outflow:{name}")),
        CompletionOperationBindingV1::new(ResourceOperationKind::ExternalOutflow, quantity),
        vec![
            account_target(state, "treasury"),
            CompletionLockedTargetV1::ExternalRecord {
                version: evidence(&format!("order-{name}")),
            },
        ],
    )
}

#[test]
fn members_settle_in_arrival_order_and_a_refused_one_leaves_nothing_behind() {
    // The treasury holds 100; two members each pay 60 out. Key order puts
    // `a` first, but `b` arrives first: `b` is paid, and `a` is the one
    // refused for want of stock.
    let mut state = world(100, 0);
    let at = minute(1);
    let found = state.accounts[&account("treasury")].revision;
    let members = vec![
        outflow_member(&state, "a", 60),
        outflow_member(&state, "b", 60),
    ];
    let certificate = batch(&mut state, POOL, "pay", at, members);
    applied(&mut state, outflow("b", found, 60, at, certificate.clone()));
    assert_eq!(state.accounts[&account("treasury")].balance, 40);

    // `a` passes its lease (it is a member, it names its own targets, which
    // the lease locks) and is refused only by the debit. The root is as `b`
    // left it: no member state, the grant's state, revision, and locks, the
    // receipts, and the account unchanged.
    let before = state.clone();
    rejected(
        &mut state,
        outflow("a", found, 60, at, certificate),
        "protected_floor",
    );
    assert_eq!(state.completion_leases, before.completion_leases);
    assert_eq!(state.accounts, before.accounts);
    assert_eq!(
        state
            .completion_leases
            .batch_member_state(&acquisition("pay"), &key("fixture:outflow:a")),
        None
    );
    assert_eq!(
        state
            .completion_leases
            .batch_member_state(&acquisition("pay"), &key("fixture:outflow:b")),
        Some(CompletionBatchMemberStateV1::Settled)
    );
    state.validate().expect("root after the refusal");
    state.validate_conservation().expect("conserved");
    assert_round_trips(&state);
}

#[test]
fn a_member_naming_a_record_an_outside_operation_moved_is_refused_as_stale() {
    let mut state = world(10, 0);
    let at = minute(1);
    let treasury = account_target(&state, "treasury");
    let found = state.accounts[&account("treasury")].revision;
    let certificate = batch(
        &mut state,
        POOL,
        "moved",
        at,
        vec![
            credit_member("a", 5, &treasury),
            credit_member("b", 5, &treasury),
        ],
    );
    let request = inflow(
        &state,
        "a",
        &account("treasury"),
        found,
        5,
        at,
        certificate.clone(),
    );
    applied(&mut state, ResourceOperationRequestV1::Credit(request));
    // A protected floor change does not check lease locks: it moves the
    // treasury past the revision the lease followed it to.
    let followed = state.accounts[&account("treasury")].revision;
    applied(
        &mut state,
        ResourceOperationRequestV1::SetProtectedFloor(ResourceProtectedFloorRequestV1 {
            operation_key: key("fixture:floor:clear"),
            account: account("treasury"),
            expected_account_revision: followed,
            policy: None,
            install: None,
        }),
    );
    // `b`, naming the treasury as the lease found it, is rebased to the
    // followed revision, not to the current one, and is refused as stale.
    let request = inflow(&state, "b", &account("treasury"), found, 5, at, certificate);
    rejected(
        &mut state,
        ResourceOperationRequestV1::Credit(request),
        "version_conflict",
    );
    assert_eq!(state.accounts[&account("treasury")].balance, 15);
    state.validate().expect("root after the stale member");
}

/// A report grant for `report_holder`, so a lease of theirs may reserve one
/// report.
fn install_report(state: &mut ResourceState, report_holder: u64) {
    state
        .install_report_grant(ResourceReportGrantV1 {
            id: ResourceReportGrantId::new(format!("fixture:report-grant:{report_holder}"))
                .expect("grant"),
            holder: holder(report_holder),
            scope: ResourceScopeId::new("fixture:scope:realm").expect("scope"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 1,
            delay_minutes: 0,
        })
        .expect("report grant");
}

#[test]
fn a_release_while_a_cart_is_on_the_road_ends_the_lease_when_it_arrives() {
    let mut state = world(100, 0);
    // The pool holder reads one report when the lease completes.
    install_report(&mut state, POOL);
    cart_demand(&mut state, "east");
    cart_demand(&mut state, "west");
    allocate(&mut state);
    let east = leg(&state, "east");
    let at = minute(1);
    let found = state.accounts[&account("treasury")].revision;
    let members = vec![start_member(&state, "east"), start_member(&state, "west")];
    let receipts = batch_lease_can_fit(&members).expect("two carts fit");
    assert_eq!(receipts, 2 + 2 * 5);
    let targets = union(&members);
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(lease_reserving(
            POOL, "carts", &targets, at, members, None, receipts, 1,
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("carts")].clone();
    applied(&mut state, start(&east, "east", found, at, certificate));

    // The west cart is not coming: the host releases the lease. The east
    // cart is on the road, so the lease stays until it arrives, and gives
    // back the revision it followed the treasury to.
    let request = release(&state, "carts");
    applied(&mut state, request);
    let leases = &state.completion_leases;
    assert_eq!(
        leases.acquisitions[&acquisition("carts")].state,
        CompletionLeaseAcquisitionStateV1::Activated
    );
    assert_eq!(
        leases.batch_member_state(&acquisition("carts"), &key("fixture:start:west")),
        Some(CompletionBatchMemberStateV1::Released)
    );
    assert_eq!(
        leases.batch_member_state(&acquisition("carts"), &key("fixture:start:east")),
        Some(CompletionBatchMemberStateV1::TransferOpen)
    );
    assert!(
        !leases
            .target_locks
            .contains_key(&account_target(&state, "treasury"))
    );
    // Its report waits for the cart.
    assert!(
        !state
            .completion_report_ready
            .contains_key(&acquisition("carts"))
    );
    // The west cart's own leg and demand, which only the released member
    // names, are free at once; the treasury, which the east cart's member
    // names too, stays locked as the lease found it.
    let west = leg(&state, "west");
    let grant_targets = &state.completion_leases.grants[&grant("carts")].target_versions;
    for target in leg_targets(&west) {
        assert!(!grant_targets.contains(&target), "{target:?}");
        assert!(!state.completion_leases.target_locks.contains_key(&target));
    }
    assert!(grant_targets.contains(&CompletionLockedTargetV1::Account {
        id: account("treasury"),
        revision: found,
    }));
    state
        .validate()
        .expect("root with the east cart on the road");
    assert_round_trips(&state);

    // So the west cart leaves the next minute under a lease of its own,
    // while the east cart is still on the road.
    let next = minute(2);
    let treasury = state.accounts[&account("treasury")].revision;
    let mut targets = vec![CompletionLockedTargetV1::Account {
        id: account("treasury"),
        revision: treasury,
    }];
    targets.extend(leg_targets(&west));
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(single_lease(
            POOL,
            "west-again",
            "fixture:start:west-again",
            &targets,
            next,
            CompletionOperationBindingV1::new(ResourceOperationKind::BeginTransfer, 10),
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("west-again")].clone();
    applied(
        &mut state,
        start(&west, "west-again", treasury, next, certificate),
    );
    assert_eq!(state.transfers[&transfer("west-again")].escrow, 10);
    state.validate().expect("root with both carts on the road");

    accept_alone(&mut state, "east", minute(1 + 24 * 60));
    assert!(
        state
            .completion_leases
            .acquisitions
            .get(&acquisition("carts"))
            .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released)
    );
    // The lease completed with the cart's arrival, so its report is ready.
    assert!(
        state
            .completion_report_ready
            .contains_key(&acquisition("carts"))
    );
    assert_eq!(state.accounts[&account("chest")].balance, 10);
    state.validate().expect("root after the east cart");
    assert_round_trips(&state);
}

/// The demand `name` of the fixtures.
fn demand_of(name: &str) -> ResourceDemandId {
    ResourceDemandId::new(format!("fixture:demand:{name}")).expect("demand")
}

/// Integration fix X1 (G-122 × G-125). The pool holder's day lease binds a
/// credit and two cart starts, and reserves 2 + 2 + 5 + 5 = 14 records when
/// it is taken. All three settle at minute 1, and the east cart arrives at
/// minute 2 under a lease of the keeper's own. The west cart is still on the
/// road, so the lease stays active until it arrives. It now holds only the
/// west start's remaining 4 records (its 5 less the start's outcome) and the
/// release's 2.
///
/// The room is cut to exactly the hot records, those 6, and one 3-record
/// closure. Two demands with one reservation each fall due at minute 30,
/// the same day. The first expires at its instant, before the west cart
/// arrives. The second waits with a deferral, because the cart's share stays
/// reserved. Counted whole, the lease would leave no room for either. A
/// restored run and an exact replay hold the same root. The next day the
/// west cart arrives and the lease completes.
#[test]
fn a_settled_member_frees_its_room_so_a_due_demand_expires_before_the_last_cart_arrives() {
    let mut root = world(100, 0);
    cart_demand(&mut root, "east");
    cart_demand(&mut root, "west");
    let due = minute(30);
    demand_expiring(&mut root, "late", due);
    demand_expiring(&mut root, "later", due);
    allocate(&mut root);
    for name in ["late", "later"] {
        assert_eq!(root.reservation_by_demand[&demand_of(name)].len(), 1);
    }
    let (east, west) = (leg(&root, "east"), leg(&root, "west"));

    let at = minute(1);
    let found = root.accounts[&account("treasury")].revision;
    let treasury = account_target(&root, "treasury");
    let members = vec![
        credit_member("tax", 7, &treasury),
        start_member(&root, "east"),
        start_member(&root, "west"),
    ];
    assert_eq!(batch_lease_can_fit(&members), Ok(2 + 2 + 5 + 5));
    let certificate = batch(&mut root, POOL, "day", at, members);
    applied(
        &mut root,
        start(&east, "east", found, at, certificate.clone()),
    );
    applied(
        &mut root,
        start(&west, "west", found, at, certificate.clone()),
    );
    let credit = inflow(
        &root,
        "tax",
        &account("treasury"),
        found,
        7,
        at,
        certificate,
    );
    applied(&mut root, ResourceOperationRequestV1::Credit(credit));
    accept_alone(&mut root, "east", minute(2));

    let day = acquisition("day");
    let leases = &root.completion_leases;
    assert_eq!(
        leases.acquisitions[&day].state,
        CompletionLeaseAcquisitionStateV1::Activated
    );
    for (member, expected) in [
        ("fixture:inflow:tax", CompletionBatchMemberStateV1::Settled),
        ("fixture:start:east", CompletionBatchMemberStateV1::Settled),
        (
            "fixture:start:west",
            CompletionBatchMemberStateV1::TransferOpen,
        ),
    ] {
        assert_eq!(
            leases.batch_member_state(&day, &key(member)),
            Some(expected),
            "{member}"
        );
    }
    assert_eq!(root.transfers[&transfer("west")].escrow, 10);
    let held = 2 + (5 - 1);
    let closure = 3;
    let hot = root.hot_terminal_records();
    root.limits.max_archive_candidates = hot + held + closure;
    root.validate().expect("the root with its room cut");

    let resource_plugin =
        ResourcePlugin::new([DomainRecordKind::new(EVIDENCE_NAMESPACE, "evidence")]);
    let plugins: [&dyn SimulationPlugin; 2] = [&resource_plugin, &ProviderPlugin];
    let scenario = Scenario::new(
        minute(3),
        vec![
            EntityRef::Person(PersonId::new(POOL)),
            EntityRef::Person(PersonId::new(CHEST_KEEPER)),
        ],
    )
    .with_domain_records(
        ["tax", "handover-east", "handover-west"]
            .iter()
            .map(|name| evidence_record(&evidence(name)))
            .chain(root.clone().into_records().expect("resource records"))
            .collect(),
    );
    let mut canwu = Canwu::new_with_plugins(125, scenario, &plugins).expect("runtime");
    enqueue_resource_demand_expiry_wake(&mut canwu)
        .expect("the wake queues")
        .expect("the due demands need a wake");
    let events = canwu.events().len();
    settle(&mut canwu, due);
    let deferrals: Vec<_> = canwu.events()[events..]
        .iter()
        .filter_map(ResourceDemandExpiryDeferredV1::from_event)
        .collect();

    // The first demand due expired at its instant, into the room the
    // settled members gave back; the second waits for room the open cart
    // still reserves.
    let swept = state(&canwu);
    assert_eq!(
        swept.demands[&demand_of("late")].status,
        DemandStatus::Expired
    );
    assert_eq!(
        swept.demands[&demand_of("later")].status,
        DemandStatus::Open
    );
    assert_eq!(swept.hot_terminal_records(), hot + closure);
    assert_eq!(deferrals.len(), 1);
    assert_eq!(deferrals[0].due, 1);
    // The west cart is still on the road, and the lease holds for it.
    assert!(swept.active_transfers.contains(&transfer("west")));
    assert_eq!(swept.transfers[&transfer("west")].escrow, 10);
    assert_eq!(
        swept.completion_leases.acquisitions[&day].state,
        CompletionLeaseAcquisitionStateV1::Activated
    );
    swept.validate().expect("root after the sweep");
    assert_round_trips(&swept);
    let restored = from_resource_snapshot_json(&canwu.snapshot_json().expect("snapshot"), &plugins)
        .expect("checked restore");
    assert_eq!(state(&restored), swept);
    assert_eq!(restored.checkpoint_hash(), canwu.checkpoint_hash());
    let replayed =
        replay_resource_from_journal(&plugins, &canwu.replay_journal()).expect("exact replay");
    assert_eq!(state(&replayed), swept);
    assert_eq!(replayed.checkpoint_hash(), canwu.checkpoint_hash());

    // The next day the west cart arrives. The room is widened first, in place
    // of the archive commit a host makes by then. The lease completes with
    // the arrival and gives up every lock.
    let mut arrived = swept;
    arrived.limits.max_archive_candidates = ResourceLimitsV1::canonical().max_archive_candidates;
    accept_alone(&mut arrived, "west", minute(1 + 24 * 60));
    assert!(
        arrived
            .completion_leases
            .acquisitions
            .get(&day)
            .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released)
    );
    assert!(
        !arrived
            .completion_leases
            .target_locks
            .values()
            .any(|owner| owner == &grant("day"))
    );
    assert_eq!(arrived.accounts[&account("chest")].balance, 20);
    arrived.validate().expect("root after the last cart");
    arrived.validate_conservation().expect("conserved");
    assert_round_trips(&arrived);
}

/// A member of `kind` under `name`, naming only its own evidence: enough for
/// a lease to be taken, which checks no member's targets against its kind.
fn member_of(kind: ResourceOperationKind, name: &str) -> CompletionBatchMemberV1 {
    CompletionBatchMemberV1::new(
        key(&format!("fixture:member:{name}")),
        CompletionOperationBindingV1::new(kind, 1),
        vec![CompletionLockedTargetV1::ExternalRecord {
            version: evidence(name),
        }],
    )
}

/// [`member_of`], declaring `reservations` closure reservations for a
/// `CompleteTransfer` and `links` intermediate links for a `BeginTransfer`.
fn member_declaring(
    kind: ResourceOperationKind,
    name: &str,
    reservations: u16,
    links: u16,
) -> CompletionBatchMemberV1 {
    match kind {
        ResourceOperationKind::CompleteTransfer => {
            member_of(kind, name).with_closure_reservations(reservations)
        }
        ResourceOperationKind::BeginTransfer => {
            member_of(kind, name).with_intermediate_links(links)
        }
        _ => member_of(kind, name),
    }
}

/// Takes a lease binding `members` reserving `receipts` on a copy of `base`.
fn activation(
    base: &ResourceState,
    suffix: &str,
    members: Vec<CompletionBatchMemberV1>,
    receipts: u16,
) -> ResourceOperationOutcome {
    let mut state = base.clone();
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(lease_reserving(
            POOL,
            suffix,
            &union(&members),
            minute(1),
            members,
            None,
            receipts,
            0,
        )))
        .expect("activation or its recorded rejection")
}

/// A recorded `limit_exceeded` rejection whose reason names `text`.
fn assert_limit(outcome: &ResourceOperationOutcome, text: &str) {
    assert_eq!(
        outcome.status,
        ResourceOperationStatus::Rejected,
        "{:?}",
        outcome.rejection_reason
    );
    assert_eq!(outcome.rejection_code.as_deref(), Some("limit_exceeded"));
    assert!(
        outcome
            .rejection_reason
            .as_deref()
            .is_some_and(|reason| reason.contains(text)),
        "{:?}",
        outcome.rejection_reason
    );
}

#[test]
fn batch_lease_can_fit_answers_as_the_lease_activation_on_every_kind_mix() {
    const KINDS: [ResourceOperationKind; 5] = [
        ResourceOperationKind::Credit,
        ResourceOperationKind::ExternalOutflow,
        ResourceOperationKind::Loss,
        ResourceOperationKind::BeginTransfer,
        ResourceOperationKind::CompleteTransfer,
    ];
    // Every multiset of kinds of 1 to `MAX_COMPLETION_BATCH_MEMBERS` members.
    fn mixes(from: usize, left: usize, current: &mut Vec<usize>, all: &mut Vec<Vec<usize>>) {
        if !current.is_empty() {
            all.push(current.clone());
        }
        if left == 0 {
            return;
        }
        for kind in from..KINDS.len() {
            current.push(kind);
            mixes(kind, left - 1, current, all);
            current.pop();
        }
    }
    let mut all = Vec::new();
    mixes(0, MAX_COMPLETION_BATCH_MEMBERS, &mut Vec::new(), &mut all);
    assert_eq!(all.len(), 461);
    let base = world(10, 0);
    let (mut fits, mut refused) = (0, 0);
    for (index, mix) in all.iter().enumerate() {
        // Each mix declares its own closure reservations (0 to 3) and
        // intermediate links (0 to 13), member by member.
        let members: Vec<_> = mix
            .iter()
            .enumerate()
            .map(|(position, kind)| {
                let reservations = u16::try_from((index + position) % 4).expect("small");
                let links = u16::try_from((3 * index + position) % 14).expect("small");
                member_declaring(
                    KINDS[*kind],
                    &format!("mix{index}-{position}"),
                    reservations,
                    links,
                )
            })
            .collect();
        let expected = 2 + members
            .iter()
            .map(|member| match member.binding.kind {
                ResourceOperationKind::Loss => 3,
                ResourceOperationKind::BeginTransfer => 5 + usize::from(member.intermediate_links),
                ResourceOperationKind::CompleteTransfer => {
                    5 + 2 * usize::from(member.closure_reservations)
                }
                _ => 2,
            })
            .sum::<usize>();
        match batch_lease_can_fit(&members) {
            Ok(receipts) => {
                fits += 1;
                assert_eq!(usize::from(receipts), expected, "{mix:?}");
                // It is taken reserving exactly that, and refused reserving
                // one record more or one fewer.
                let suffix = format!("mix{index}");
                assert_applied(&activation(&base, &suffix, members.clone(), receipts));
                assert_limit(
                    &activation(&base, &suffix, members.clone(), receipts + 1),
                    if receipts == MAX_BATCH_COMPLETION_RECEIPTS {
                        "lifecycle maxima"
                    } else {
                        "exactly"
                    },
                );
                assert_limit(
                    &activation(&base, &suffix, members, receipts - 1),
                    "exactly",
                );
            }
            Err(reason) => {
                refused += 1;
                assert_eq!(
                    reason,
                    CompletionBatchBudgetReasonV1::TerminalRecords {
                        needed: expected,
                        cap: 64
                    },
                    "{mix:?}"
                );
                assert_limit(
                    &activation(
                        &base,
                        &format!("mix{index}"),
                        members,
                        MAX_BATCH_COMPLETION_RECEIPTS,
                    ),
                    "terminal records",
                );
            }
        }
    }
    assert!(fits > 0 && refused > 0, "{fits} fit, {refused} refused");
    // Six credits reserve 14; three acceptances of one-leg demands 23. Four
    // cart starts with no intermediate link fit (22), and with thirteen each
    // (74) they do not; nor do six acceptances of three-leg demands (68).
    let credits: Vec<_> = (0..6)
        .map(|index| member_of(ResourceOperationKind::Credit, &format!("c{index}")))
        .collect();
    assert_eq!(batch_lease_can_fit(&credits), Ok(14));
    let ends: Vec<_> = (0..3)
        .map(|index| {
            member_declaring(
                ResourceOperationKind::CompleteTransfer,
                &format!("t{index}"),
                1,
                0,
            )
        })
        .collect();
    assert_eq!(batch_lease_can_fit(&ends), Ok(23));
    let starts = |links| -> Vec<_> {
        (0..4)
            .map(|index| {
                member_declaring(
                    ResourceOperationKind::BeginTransfer,
                    &format!("s{index}"),
                    0,
                    links,
                )
            })
            .collect()
    };
    assert_eq!(batch_lease_can_fit(&starts(0)), Ok(22));
    assert_eq!(
        batch_lease_can_fit(&starts(MAX_BATCH_MEMBER_INTERMEDIATE_LINKS)),
        Err(CompletionBatchBudgetReasonV1::TerminalRecords {
            needed: 74,
            cap: 64
        })
    );
    let long_ends: Vec<_> = (0..6)
        .map(|index| {
            member_declaring(
                ResourceOperationKind::CompleteTransfer,
                &format!("l{index}"),
                3,
                0,
            )
        })
        .collect();
    assert_eq!(
        batch_lease_can_fit(&long_ends),
        Err(CompletionBatchBudgetReasonV1::TerminalRecords {
            needed: 68,
            cap: 64
        })
    );
    // The helper answers for records only: a full batch lease costs 1,024
    // units a record besides the recipe's other terms, which its partition
    // must hold.
    let full = CompletionCapacityRecipeV1 {
        receipts: MAX_BATCH_COMPLETION_RECEIPTS,
        mutations: 2,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    assert_eq!(full.batch_lease_units(), Ok(64 * 1_024 + 2 * 256 + 1));
    assert!(full.canonical_units().is_err());
    assert_eq!(
        batch_lease_can_fit(&[]),
        Err(CompletionBatchBudgetReasonV1::Empty)
    );
    let seven: Vec<_> = (0..7)
        .map(|index| member_of(ResourceOperationKind::Credit, &format!("s{index}")))
        .collect();
    assert_eq!(
        batch_lease_can_fit(&seven),
        Err(CompletionBatchBudgetReasonV1::TooManyMembers { members: 7 })
    );
    assert_eq!(
        batch_lease_can_fit(&[member_of(ResourceOperationKind::Consume, "x")]),
        Err(CompletionBatchBudgetReasonV1::UnbatchableKind {
            kind: ResourceOperationKind::Consume
        })
    );
}

#[test]
fn a_cart_acceptance_reserves_its_demands_whole_closure() {
    let mut state = world(100, 0);
    cart_demand(&mut state, "east");
    cart_demand(&mut state, "west");
    allocate(&mut state);
    // Each cart starts under a lease of its own, a minute apart.
    for (name, at) in [("east", minute(1)), ("west", minute(2))] {
        let members = vec![start_member(&state, name)];
        let certificate = batch(&mut state, POOL, &format!("start-{name}"), at, members);
        let leg = leg(&state, name);
        let revision = state.accounts[&account("treasury")].revision;
        applied(&mut state, start(&leg, name, revision, at, certificate));
    }

    // Each cart's demand has one reservation, so its acceptance writes 7
    // records when it closes the demand: outcome, receipt, fulfillment,
    // transfer, demand, leg, and reservation.
    assert_eq!(
        state.demand_closure_reservations(&transfer("east")),
        Some(1)
    );
    let next_day = minute(1 + 24 * 60);
    let members = vec![
        accept_member(&state, "east"),
        accept_member(&state, "west"),
        credit_member("tax", 5, &account_target(&state, "chest")),
    ];
    assert_eq!(batch_lease_can_fit(&members), Ok(2 + 7 + 7 + 2));

    // A member that reserves the closure of fewer reservations than its
    // demand holds is refused when the lease is taken.
    let short = vec![accept_member_reserving(&state, "east", 0)];
    let receipts = batch_lease_can_fit(&short).expect("fits");
    assert_eq!(receipts, 2 + 5);
    let mut refused = state.clone();
    let outcome = refused
        .apply_operation(&ResourceOperationRequestV1::Completion(lease_reserving(
            CHEST_KEEPER,
            "short",
            &union(&short),
            next_day,
            short,
            None,
            receipts,
            0,
        )))
        .expect("recorded rejection");
    assert_limit(&outcome, "fewer reservations");

    // Reserving them all, both carts and the tax settle under one lease.
    let chest = state.accounts[&account("chest")].revision;
    let certificate = batch(&mut state, CHEST_KEEPER, "arrivals", next_day, members);
    let cart = state.transfers[&transfer("east")].revision;
    let written = state.hot_terminal_records();
    applied(
        &mut state,
        accept_local("east", cart, chest, next_day, certificate),
    );
    assert_eq!(state.accounts[&account("chest")].balance, 10);
    // The member wrote the 7 records it reserved, and the cart's start lease
    // its start's receipt.
    assert_eq!(state.hot_terminal_records(), written + 7 + 1);
    state.validate().expect("root after the first arrival");
    assert_round_trips(&state);
}

#[test]
fn an_acceptance_whose_demand_gained_a_reservation_is_refused_alone() {
    let mut state = world_of(100, 0, true);
    cart_demand(&mut state, "east");
    allocate(&mut state);
    let east = leg(&state, "east");
    let members = vec![start_member(&state, "east")];
    let certificate = batch(&mut state, POOL, "start-east", minute(1), members);
    let revision = state.accounts[&account("treasury")].revision;
    applied(
        &mut state,
        start(&east, "east", revision, minute(1), certificate),
    );

    // On the arrival day the keeper's lease reserves the closure of the one
    // reservation the cart's demand holds, beside a credit.
    let next_day = minute(1 + 24 * 60);
    let chest = state.accounts[&account("chest")].revision;
    let members = vec![
        accept_member(&state, "east"),
        credit_member("tax", 5, &account_target(&state, "chest")),
    ];
    assert_eq!(members[0].closure_reservations, 1);
    let arrivals = batch(&mut state, CHEST_KEEPER, "arrivals", next_day, members);

    // Before the cart lands, the demand is raised to 20 and an allocation
    // pass reserves a second leg for it, a second cart to the clerk's vault,
    // which starts and lands under the pool's and the clerk's own leases.
    let demand = ResourceDemandId::new("fixture:demand:east").expect("demand");
    let current = state.demands[&demand].clone();
    applied(
        &mut state,
        ResourceOperationRequestV1::AmendDemand(ResourceAmendDemandRequestV1 {
            operation_key: key("fixture:amend:east"),
            expected_demand_revision: current.revision,
            replacement: ResourceDemand {
                requested: 20,
                ..current
            },
        }),
    );
    let expected_state_revision = state.state_revision;
    applied(
        &mut state,
        ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: key("fixture:allocate:again"),
            expected_state_revision,
            at: SimTime::EPOCH,
            candidate_limit: 8,
        }),
    );
    let second = state
        .allocation_legs
        .values()
        .find(|leg| leg.demand == demand && leg.id != east.id)
        .cloned()
        .expect("a second leg");
    assert_eq!(
        state.demand_closure_reservations(&transfer("east")),
        Some(2)
    );
    let treasury = state.accounts[&account("treasury")].revision;
    let mut targets = vec![CompletionLockedTargetV1::Account {
        id: account("treasury"),
        revision: treasury,
    }];
    targets.extend(leg_targets(&second));
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(single_lease(
            POOL,
            "start-east2",
            "fixture:start:east2",
            &targets,
            next_day,
            CompletionOperationBindingV1::new(ResourceOperationKind::BeginTransfer, 10),
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("start-east2")].clone();
    applied(
        &mut state,
        start_to(&second, "east2", treasury, next_day, certificate, "vault"),
    );
    let cart = state.transfers[&transfer("east2")].revision;
    let vault = state.accounts[&account("vault")].revision;
    let targets = [
        CompletionLockedTargetV1::Account {
            id: account("vault"),
            revision: vault,
        },
        CompletionLockedTargetV1::Transfer {
            id: transfer("east2"),
            revision: cart,
        },
        CompletionLockedTargetV1::ExternalRecord {
            version: evidence("handover-east2"),
        },
    ];
    applied(
        &mut state,
        ResourceOperationRequestV1::Completion(single_lease(
            CLERK,
            "accept-east2",
            "fixture:accept:east2",
            &targets,
            next_day,
            CompletionOperationBindingV1::new(ResourceOperationKind::CompleteTransfer, 10)
                .with_disposition(ResourceTransferDispositionKindV1::AcceptLocal),
        )),
    );
    let certificate = state.completion_leases.certificates[&acquisition("accept-east2")].clone();
    applied(
        &mut state,
        accept_into("east2", "vault", cart, vault, next_day, certificate),
    );
    assert_eq!(state.accounts[&account("vault")].balance, 10);

    // The first cart lands: its acceptance would close the demand with two
    // reservations, over the one its member reserved. It is refused alone,
    // and nothing else is written.
    let before = state.clone();
    let cart = state.transfers[&transfer("east")].revision;
    let outcome = state
        .apply_operation(&accept_local("east", cart, chest, next_day, arrivals))
        .expect("recorded rejection");
    assert_limit(&outcome, "2 reservations, over the 1");
    assert_eq!(state.accounts, before.accounts);
    assert_eq!(state.transfers, before.transfers);
    assert_eq!(state.demands, before.demands);
    assert_eq!(state.transfers[&transfer("east")].escrow, 10);
    assert_eq!(
        state.completion_leases.batch_members,
        before.completion_leases.batch_members
    );
    assert_eq!(
        state
            .completion_leases
            .batch_member_state(&acquisition("arrivals"), &key("fixture:accept:east")),
        None
    );
    // The rejection took the member's key.
    assert_eq!(
        state.outcomes[&key("fixture:accept:east")].status,
        ResourceOperationStatus::Rejected
    );
    state.validate().expect("root after the refusal");
    assert_round_trips(&state);
}

/// The transport link of execution 7 on `leg`.
fn road(leg: u64) -> TransportExecutionLink {
    TransportExecutionLink {
        execution: canwu_api::TransportExecutionId(7),
        itinerary_revision: canwu_api::ItineraryRevisionId(1),
        leg_execution: Some(canwu_api::LegExecutionId(leg)),
        handoff: None,
        capacity_booking: None,
    }
}

/// The advance of the cart `name` to `progress` on `link`, as `state` holds
/// the cart now.
fn advance(
    state: &ResourceState,
    name: &str,
    step: u64,
    progress: TransferProgressV1,
    link: TransportExecutionLink,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::AdvanceTransfer(ResourceTransferProgressRequestV1 {
        operation_key: key(&format!("fixture:advance:{name}:{step}")),
        transfer: transfer(name),
        expected_transfer_revision: state.transfers[&transfer(name)].revision,
        progress,
        transport: link,
        transport_evidence: evidence(&format!("road-{name}-{step}")),
    })
}

#[test]
fn a_cart_records_only_the_intermediate_links_its_member_reserved() {
    let mut state = world(100, 0);
    cart_demand(&mut state, "east");
    allocate(&mut state);
    let east = leg(&state, "east");
    let at = minute(1);
    let found = state.accounts[&account("treasury")].revision;
    let members = vec![start_member(&state, "east").with_intermediate_links(1)];
    assert_eq!(batch_lease_can_fit(&members), Ok(2 + 5 + 1));
    let certificate = batch(&mut state, POOL, "east", at, members);
    applied(&mut state, start(&east, "east", found, at, certificate));

    // The dispatch and the one reserved intermediate link are recorded; a
    // second intermediate link is refused, and the cart still arrives.
    let request = advance(&state, "east", 0, TransferProgressV1::InTransit, road(1));
    applied(&mut state, request);
    let request = advance(&state, "east", 1, TransferProgressV1::InTransit, road(2));
    applied(&mut state, request);
    let request = advance(&state, "east", 2, TransferProgressV1::InTransit, road(3));
    let outcome = state.apply_operation(&request).expect("recorded rejection");
    assert_limit(&outcome, "intermediate links its member reserved");
    let request = advance(
        &state,
        "east",
        3,
        TransferProgressV1::ArrivalPending,
        road(3),
    );
    applied(&mut state, request);
    assert_eq!(state.transfers[&transfer("east")].link_history.len(), 3);
    state.validate().expect("root with the cart arrived");
    assert_round_trips(&state);
}

#[test]
fn a_batch_is_refused_when_misshapen() {
    let envelope = || {
        EligibilityEnvelopeV1::new(
            Vec::new(),
            BTreeMap::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("envelope")
    };
    let treasury = CompletionLockedTargetV1::Account {
        id: account("treasury"),
        revision: ResourceRevision::INITIAL,
    };
    // No member, too many, a key twice, a kind a batch does not bind, a
    // reserved key, a member without targets, and one remittance named by
    // two members.
    assert!(envelope().bound_to_batch(Vec::new()).is_err());
    assert!(
        envelope()
            .bound_to_batch(
                (0..=MAX_COMPLETION_BATCH_MEMBERS)
                    .map(|index| credit_member(&format!("m{index}"), 1, &treasury))
                    .collect()
            )
            .is_err()
    );
    assert!(
        envelope()
            .bound_to_batch(vec![
                credit_member("a", 1, &treasury),
                credit_member("a", 2, &treasury)
            ])
            .is_err()
    );
    assert!(
        envelope()
            .bound_to_batch(vec![member_of(ResourceOperationKind::Consume, "x")])
            .is_err()
    );
    assert!(
        envelope()
            .bound_to_batch(vec![CompletionBatchMemberV1::new(
                key("resource:completion:forged"),
                CompletionOperationBindingV1::new(ResourceOperationKind::Credit, 1),
                vec![treasury.clone()],
            )])
            .is_err()
    );
    assert!(
        envelope()
            .bound_to_batch(vec![CompletionBatchMemberV1::new(
                key("fixture:inflow:bare"),
                CompletionOperationBindingV1::new(ResourceOperationKind::Credit, 1),
                Vec::new(),
            )])
            .is_err()
    );
    // Closure reservations or intermediate links on a member of another
    // kind, and more links than a transfer records.
    assert!(
        envelope()
            .bound_to_batch(vec![
                credit_member("a", 1, &treasury).with_closure_reservations(1)
            ])
            .is_err()
    );
    assert!(
        envelope()
            .bound_to_batch(vec![
                member_declaring(ResourceOperationKind::CompleteTransfer, "x", 1, 0)
                    .with_intermediate_links(1)
            ])
            .is_err()
    );
    assert!(
        envelope()
            .bound_to_batch(vec![member_declaring(
                ResourceOperationKind::BeginTransfer,
                "x",
                0,
                MAX_BATCH_MEMBER_INTERMEDIATE_LINKS + 1
            )])
            .is_err()
    );
    let mut shared = credit_member("b", 1, &treasury);
    shared.targets = credit_member("a", 1, &treasury).targets;
    assert!(
        envelope()
            .bound_to_batch(vec![credit_member("a", 1, &treasury), shared])
            .is_err()
    );
    // Members are kept in key order, each member's targets sorted.
    let batch = envelope()
        .bound_to_batch(vec![
            credit_member("b", 1, &treasury),
            credit_member("a", 1, &treasury),
        ])
        .expect("batch");
    assert_eq!(
        batch
            .operation_batch
            .iter()
            .map(|member| member.operation_key.as_str())
            .collect::<Vec<_>>(),
        ["fixture:inflow:a", "fixture:inflow:b"]
    );
    batch.validate().expect("canonical batch");
    assert_ne!(batch.digest, envelope().digest);

    // An envelope without a batch encodes and digests exactly as in 0.30.0,
    // unbound or bound to one operation, and a lease book without batch
    // leases encodes no member states.
    assert_eq!(
        envelope().digest,
        "86d2e8724f4e70196038b87dd2a2c6c66064924398f18d3d8178c6d125635914"
    );
    let bound = envelope()
        .bound_to(CompletionOperationBindingV1::new(
            ResourceOperationKind::Credit,
            40,
        ))
        .expect("bound envelope");
    assert_eq!(
        bound.digest,
        "53c2a9155eb5d488c18664bc9c67ffa4fa4424a9efab2a5f9e8e49c7950711b7"
    );
    for encoded in [
        serde_json::to_string(&envelope()).expect("encoding"),
        serde_json::to_string(&bound).expect("encoding"),
    ] {
        assert!(!encoded.contains("operation_batch"), "{encoded}");
    }
    assert!(
        !serde_json::to_string(&CompletionLeaseBookV1::default())
            .expect("encoding")
            .contains("batch_members")
    );

    // A batch lease is taken in a single step with the resource plugin as
    // its only participant.
    let mut state = world(10, 0);
    let at = minute(1);
    let members = vec![credit_member("a", 1, &account_target(&state, "treasury"))];
    let ResourceCompletionOperationV1::SingleStepLease(mut shared) =
        lease(POOL, "shared", &union(&members), at, members, None)
    else {
        unreachable!("a single-step lease");
    };
    shared
        .lease
        .expected_participants
        .insert(PROVIDER.to_owned());
    let outcome = state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::SingleStepLease(shared.clone()),
        ))
        .expect("recorded rejection");
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
    let outcome = state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(RequestCompletionLeaseV1 {
                expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
                ..shared.lease
            }),
        ))
        .expect("recorded rejection");
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
    assert!(
        outcome
            .rejection_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("single step")),
        "{:?}",
        outcome.rejection_reason
    );
}
