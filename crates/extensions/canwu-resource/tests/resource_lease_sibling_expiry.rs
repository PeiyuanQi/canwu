//! A completion lease whose grants fall due at different boundaries.
//!
//! Each participant's grant reserves the recipe's units and falls due
//! `PREACTIVATION_LEASE_TTL_BOUNDARIES` after the boundary that granted it, so
//! two participants granted at different boundaries fall due at different
//! boundaries. When the earliest one expires, the whole acquisition expires and
//! leaves the root. Its other grants, one prepared and one still held, expire
//! with it and give their reserved units back. The boundary that expires the
//! first grant settles, and the root's reserved total comes back to zero
//! (E-70).

use canwu_api::{
    BoundaryRequest, Canwu, EntityRef, KnowledgeHolderRef, PersonId, Scenario, SimTime,
    SimulationPlugin,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};

const NAMESPACE: &str = "fixture.resource";
const CUSTODIAN: u64 = 1;
/// The second and third participants. The resource plugin admits grants for
/// any participant the acquisition expects; no plugin of that name is needed
/// to hold one.
const OTHER: &str = "fixture-other";
const THIRD: &str = "fixture-third";

fn holder() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(CUSTODIAN))
}

fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}

fn account() -> ResourceAccountId {
    ResourceAccountId::new("fixture:account:opening").expect("account")
}

fn acquisition() -> CompletionLeaseAcquisitionId {
    CompletionLeaseAcquisitionId::new("fixture:lease:siblings").expect("acquisition")
}

fn early() -> CompletionCapacityGrantId {
    CompletionCapacityGrantId::new("fixture:grant:early").expect("grant")
}

fn late() -> CompletionCapacityGrantId {
    CompletionCapacityGrantId::new("fixture:grant:late").expect("grant")
}

fn last() -> CompletionCapacityGrantId {
    CompletionCapacityGrantId::new("fixture:grant:last").expect("grant")
}

/// A root with one custodian, a completion-capacity partition for it, one
/// account, and a requested completion acquisition that expects the resource
/// plugin and two other participants.
fn world() -> ResourceState {
    let unit = ResourceUnitRevisionId::new("fixture:unit:measure:v1").expect("unit");
    let resource =
        ResourceDefinitionRevisionId::new("fixture:resource:stock:v1").expect("resource");
    let mut state = ResourceState::empty(ResourceLimitsV1::canonical()).expect("state");
    state
        .install_run_budget(
            RunBudgetRevisionV1 {
                revision: ResourceRevision::INITIAL,
                total_completion_units: 2_000_000,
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
                    root_acquisition_cap_per_sim_time: 8,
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
            id: unit.clone(),
            revision: ResourceRevision::INITIAL,
            symbol: "u".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: "0".repeat(64),
        })
        .expect("unit");
    state
        .install_definition(ResourceDefinitionRevision {
            id: resource.clone(),
            resource: ResourceDefinitionId::new("fixture:resource:stock").expect("definition"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: unit.clone(),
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
            id: account(),
            revision: ResourceRevision::INITIAL,
            custodian: holder(),
            resource_revision: resource,
            unit_revision: unit,
            balance: 10,
            capacity: None,
            protected_floor_policy: None,
            closed: false,
            place_scope: None,
        })
        .expect("account");
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(RequestCompletionLeaseV1 {
                id: acquisition(),
                operation_key: key("fixture:operation:siblings"),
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
                expected_participants: BTreeSet::from([
                    PLUGIN_NAME.to_owned(),
                    OTHER.to_owned(),
                    THIRD.to_owned(),
                ]),
                policy_class: CompletionPolicyClassV1::Guaranteed,
            }),
        ))
        .expect("acquire");
    state
}

fn state(canwu: &Canwu) -> ResourceState {
    resource_state(canwu)
        .expect("the whole root reads")
        .expect("resource state")
        .1
}

fn last_boundary(canwu: &Canwu) -> u64 {
    canwu
        .boundaries()
        .last()
        .map_or(0, |boundary| boundary.id.get())
}

fn settle(canwu: &mut Canwu) {
    let boundary = last_boundary(canwu) + 1;
    if let Err(error) = canwu.settle_boundary(BoundaryRequest::at(canwu.time())) {
        panic!("boundary {boundary} failed: {error:?}");
    }
}

/// Queues one participant's grant, at the boundary that will settle it.
fn grant(canwu: &mut Canwu, grant_id: CompletionCapacityGrantId, owner: &str) {
    let revision = state(canwu).completion_leases.acquisitions[&acquisition()].revision;
    let current_boundary = last_boundary(canwu) + 1;
    enqueue_resource_completion_operation(
        canwu,
        canwu.time(),
        &ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
            grant_id,
            acquisition: acquisition(),
            expected_acquisition_revision: revision,
            owner_plugin: owner.to_owned(),
            target_versions: vec![CompletionLockedTargetV1::Account {
                id: account(),
                revision: ResourceRevision::INITIAL,
            }],
            current_boundary,
        }),
    )
    .expect("grant queues");
}

/// Queues the prepare of a held grant, at the boundary that will settle it.
fn prepare(canwu: &mut Canwu, grant_id: CompletionCapacityGrantId) {
    let root = state(canwu);
    let lease = &root.completion_leases.acquisitions[&acquisition()];
    let expected_grant_revision = root.completion_leases.grants[&grant_id].revision;
    let request = ResourceCompletionOperationV1::Prepare(PrepareCompletionCapacityV1 {
        acquisition: acquisition(),
        expected_acquisition_revision: lease.revision,
        grant: grant_id,
        expected_grant_revision,
        current_boundary: last_boundary(canwu) + 1,
        eligibility_envelope_digest: lease.eligibility_envelope.digest.clone(),
    });
    enqueue_resource_completion_operation(canwu, canwu.time(), &request).expect("prepare queues");
}

#[test]
fn a_sibling_grant_gives_back_its_units_when_its_lease_expires() {
    let resource = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&resource];
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(world().into_records().expect("the root persists"));
    let mut canwu = Canwu::new_with_plugins(21, scenario, &plugins).expect("runtime");

    // Three participants granted at three boundaries in a row, so their
    // grants fall due at three boundaries in a row; the middle one is then
    // prepared, well before its activation guard.
    let first = last_boundary(&canwu) + 1;
    let early_due = first + PREACTIVATION_LEASE_TTL_BOUNDARIES;
    for (grant_id, owner) in [(early(), PLUGIN_NAME), (late(), OTHER), (last(), THIRD)] {
        grant(&mut canwu, grant_id, owner);
        settle(&mut canwu);
    }
    prepare(&mut canwu, late());
    settle(&mut canwu);
    assert!(last_boundary(&canwu) < early_due);

    let root = state(&canwu);
    let leases = &root.completion_leases;
    assert_eq!(
        leases.acquisitions[&acquisition()].state,
        CompletionLeaseAcquisitionStateV1::Preparing
    );
    for (grant_id, expected, due) in [
        (early(), CompletionGrantStateV1::Held, early_due),
        (late(), CompletionGrantStateV1::Prepared, early_due + 1),
        (last(), CompletionGrantStateV1::Held, early_due + 2),
    ] {
        assert_eq!(leases.grants[&grant_id].state, expected, "{grant_id:?}");
        assert_eq!(
            leases.grants[&grant_id].expires_after_boundary, due,
            "{grant_id:?}"
        );
    }
    let target = CompletionLockedTargetV1::Account {
        id: account(),
        revision: ResourceRevision::INITIAL,
    };
    assert_eq!(leases.target_locks.get(&target), Some(&late()));
    let per_grant = leases.grants[&early()].reserved_units;
    assert!(per_grant > 0);
    assert_eq!(leases.reserved_units, 3 * per_grant);

    // The early grant's own expiry tick expires it, and with it the lease.
    // The boundary settles, and the other grants' units leave with the
    // lease. Retirement also drops the retired grants' locks, so the lock
    // check alone would not catch a leak; the boundary settling and the
    // reserved total do.
    while last_boundary(&canwu) < early_due {
        settle(&mut canwu);
    }
    let root = state(&canwu);
    root.validate().expect("the root still validates");
    let leases = &root.completion_leases;
    assert!(
        !leases.acquisitions.contains_key(&acquisition()),
        "the expired lease left the root"
    );
    assert!(leases.grants.is_empty(), "every grant left with it");
    assert!(leases.expiry_due.is_empty());
    assert!(leases.target_locks.is_empty());
    assert_eq!(leases.reserved_units, 0, "no reserved units leaked");

    // Later boundaries, the other grants' own due ones included, still
    // settle.
    while last_boundary(&canwu) < early_due + 3 {
        settle(&mut canwu);
    }
    assert_eq!(state(&canwu).completion_leases.reserved_units, 0);
}
