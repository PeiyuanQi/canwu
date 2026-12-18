//! G-140 (resource archive horizon), CM Design's ruling D1: economy
//! `AuthorizeResourceConsumption` checks that the intent's key may be
//! pinned. An intent that reuses an operation key whose resource outcome is
//! archived behind the resource archive line is refused as the command's
//! recorded refusal (`idempotency_conflict`), and the boundary commits.
//!
//! The run is the grain harness under a resource archive horizon limit of
//! one hour. After two months, an ordinary resource archive commit takes
//! every hot candidate, the resource outcomes among them. Horizon advances
//! two hours apart then move the line past that commit, so its outcomes
//! (pinned by no holder once their intents retired) are behind the line.
//!
//! What it proves:
//! - a control intent with a fresh operation key authorizes, at the same
//!   boundary state, so the intent itself is well formed;
//! - an intent reusing an archived key behind the line settles as a
//!   recorded refusal with `idempotency_conflict`, the economy does not hold
//!   it, and every boundary settles.
//!
//! Why it fails on a wrong build: without the check the reused intent
//! authorizes (`rejection_code` is `None` and the economy holds it), which
//! the refusal assertion catches. A check that failed the boundary instead
//! of recording a refusal fails the settle's `expect`.
//!
//! **Unconfirmed until the first run** (the package rules allow compiling
//! only): that two months of the grain run leave a hot allocation leg and
//! resource outcomes among the candidates, and that three advances move the
//! line past the ordinary commit.

use canwu_api::{
    BoundaryRequest, CommandEnvelope, CommandRequest, CommandRequestId, Issuer, KnowledgeHolderRef,
    PersonId, SimDuration, SimTime,
};
use canwu_economy_reference::{
    EconomyCommandV1, EconomyOperationId, EconomyOperationV1, EconomyReferenceLimitsV1,
    EconomyReferenceStateV1, GrainDecision, GrainHarness, GrainHarnessTestOptions, economy_command,
    economy_reference_state,
};
use canwu_force_supply_reference::ForceSupplyReferenceLimitsV1;
use canwu_resource::{
    RESOURCE_ARCHIVE_PIN_ARCHIVE, ResourceAllocationLegVersionV1, ResourceArchiveHorizonLimitsV1,
    ResourceArchiveMaintenanceDispositionV1, ResourceArchiveStepBudgetV1, ResourceArchiveStore,
    ResourceConsumptionId, ResourceConsumptionIntentId, ResourceConsumptionIntentStatusV1,
    ResourceConsumptionIntentV1, ResourceLimitsV1, ResourceOperationKey, ResourceState,
    ResourceTerminalRecordKeyV1 as Key,
};

/// The economy manager of the grain harness.
const MANAGER: PersonId = PersonId::new(1);
/// The minutes between two horizon advances; more than the horizon limit.
const ADVANCE_EVERY_MINUTES: i64 = 120;
/// The most advances the test opens before it gives up.
const MAX_ADVANCES: usize = 6;
/// The most steps one advance takes before it gives up.
const MAX_STEPS: usize = 64;

fn economy(harness: &GrainHarness) -> EconomyReferenceStateV1 {
    economy_reference_state(harness.canwu())
        .expect("economy state")
        .expect("economy runtime")
        .1
}

fn resource_root(harness: &GrainHarness) -> ResourceState {
    canwu_resource::resource_state(harness.canwu())
        .expect("resource state query")
        .expect("resource state")
        .1
}

fn settle(harness: &mut GrainHarness, at: SimTime) {
    harness
        .canwu_mut()
        .settle_boundary(BoundaryRequest::at(at))
        .expect("the boundary settles");
}

/// Enqueues `prepared`, settles it at `at` and acknowledges its retention;
/// the commit applies.
fn settle_resource_commit(
    harness: &mut GrainHarness,
    store: &dyn ResourceArchiveStore,
    prepared: &canwu_resource::PreparedResourceArchiveBatchV1,
    at: SimTime,
) {
    let ingress = canwu_resource::enqueue_resource_archive(harness.canwu_mut(), prepared, store)
        .expect("enqueue the resource archive commit");
    settle(harness, at);
    let receipt = resource_root(harness)
        .archive_maintenance_receipts
        .values()
        .find(|receipt| receipt.retention_handle_id == ingress.retention_handle_id)
        .cloned()
        .expect("the commit's receipt");
    assert_eq!(
        (receipt.disposition, receipt.horizon_refusal),
        (ResourceArchiveMaintenanceDispositionV1::Applied, None),
        "the resource archive commit applies"
    );
    canwu_resource::finalize_resource_archive_retention(harness.canwu_mut(), store, &ingress)
        .expect("acknowledge the commit's retention");
    settle(harness, at);
}

/// Opens one resource horizon advance at `at` and steps it, with the run's
/// own pins, until nothing is due.
fn advance(harness: &mut GrainHarness, store: &dyn ResourceArchiveStore, at: SimTime) {
    settle(harness, at);
    let mut open = true;
    for _ in 0..MAX_STEPS {
        let pins = harness
            .canwu()
            .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
            .expect("resource archive pins");
        let root = resource_root(harness);
        let Some(prepared) = root
            .prepare_resource_archive_horizon(
                root.limits.max_archive_candidates,
                ResourceArchiveStepBudgetV1::default(),
                open,
                store,
                at,
                None,
                &pins,
            )
            .expect("prepare a horizon step")
        else {
            return;
        };
        open = false;
        settle_resource_commit(harness, store, &prepared, at);
    }
    panic!("a horizon advance did not finish in {MAX_STEPS} steps");
}

/// Whether `key`'s outcome is archived where a pin may not reach it: the
/// host-side form of the economy's check.
fn behind_the_line(root: &ResourceState, store: &dyn ResourceArchiveStore, key: &Key) -> bool {
    !canwu_resource::resource_archive_pin_admissible(root, store, key).expect("admissibility")
        && !matches!(
            canwu_resource::archived_resource_terminal_record(root, store, key)
                .expect("resource archive lookup"),
            canwu_api::ArchivedRecordV1::Absent
        )
}

/// A sealed consumption intent on `leg` with `operation_key`; `label` makes
/// its intent and consumption IDs fresh.
fn intent(
    leg: &canwu_resource::ResourceAllocationLeg,
    operation_key: ResourceOperationKey,
    label: &str,
) -> ResourceConsumptionIntentV1 {
    ResourceConsumptionIntentV1 {
        id: ResourceConsumptionIntentId::new(format!(
            "canwu.economy-reference:resource-consumption-intent:g140-d1-{label}"
        ))
        .expect("intent ID"),
        provider_plugin: canwu_economy_reference::PLUGIN_NAME.to_owned(),
        demand: leg.demand.clone(),
        demand_revision: leg.demand_revision,
        allocation: ResourceAllocationLegVersionV1::from(leg),
        account: leg.account.clone(),
        expected_account_revision: leg.account_revision,
        consumption_id: ResourceConsumptionId::new(format!(
            "canwu.economy-reference:consumption:g140-d1-{label}"
        ))
        .expect("consumption ID"),
        operation_key,
        quantity: leg.quantity,
        status: ResourceConsumptionIntentStatusV1::Authorized,
        semantic_digest: String::new(),
    }
    .seal()
    .expect("a sealed intent")
}

/// Queues `intent` as an `AuthorizeResourceConsumption` of the manager at
/// `at`, settles it and returns its operation ID.
fn authorize(
    harness: &mut GrainHarness,
    intent: ResourceConsumptionIntentV1,
    request: u64,
    at: SimTime,
) -> EconomyOperationId {
    let operation_id = EconomyOperationId::new(format!(
        "canwu.economy-reference:operation:g140-d1-{request}"
    ))
    .expect("operation ID");
    let command = economy_command(&EconomyCommandV1 {
        holder: KnowledgeHolderRef::Person(MANAGER),
        operation_id: operation_id.clone(),
        expected_runtime_revision: economy(harness).revision,
        operation: EconomyOperationV1::AuthorizeResourceConsumption { intent },
    })
    .expect("command");
    let canwu = harness.canwu_mut();
    let revision = canwu.revision();
    canwu
        .enqueue_command(
            at,
            0,
            CommandRequest::new(
                CommandRequestId::new(request),
                revision,
                CommandEnvelope::new(Issuer::Actor(MANAGER), command).at_time(at),
            ),
        )
        .expect("the command queues");
    settle(harness, at);
    settle(harness, at);
    operation_id
}

/// CM Design's D1; see the file's documentation.
#[test]
fn reusing_an_operation_key_archived_behind_the_line_is_a_recorded_refusal() {
    let mut harness = GrainHarness::with_test_options(
        EconomyReferenceLimitsV1::canonical(),
        ForceSupplyReferenceLimitsV1::canonical(),
        &GrainHarnessTestOptions {
            resource_limits: Some(ResourceLimitsV1 {
                archive_horizon: Some(ResourceArchiveHorizonLimitsV1 {
                    min_age: SimDuration::minutes(60),
                }),
                ..ResourceLimitsV1::canonical()
            }),
            seeded_externality_outcomes: 0,
        },
    )
    .expect("composition under a resource archive horizon limit");
    let store = harness.resource_archive_store();
    let store = store.as_ref();
    for decision in [GrainDecision::Balanced, GrainDecision::ReliefFirst] {
        harness.advance_month(decision).expect("month");
    }

    // A real leg for the intents, and the outcome keys an ordinary commit
    // takes.
    let mut at = harness.canwu().time() + SimDuration::minutes(1);
    settle(&mut harness, at);
    let root = resource_root(&harness);
    let leg = root
        .allocation_legs
        .values()
        .next()
        .cloned()
        .expect("the grain run leaves an allocation leg in the resource root");
    let outcomes: Vec<ResourceOperationKey> = root
        .terminal_archive_candidates
        .values()
        .filter_map(|key| match key {
            Key::Outcome(operation_key) => Some(operation_key.clone()),
            _ => None,
        })
        .collect();
    assert!(
        !outcomes.is_empty(),
        "resource outcomes wait for the archive"
    );
    let limit = root
        .terminal_archive_candidates
        .len()
        .min(root.limits.max_archive_candidates);
    let prepared = root
        .prepare_resource_archive(limit, store)
        .expect("prepare an ordinary resource archive commit");
    settle_resource_commit(&mut harness, store, &prepared, at);

    // Advances move the line past the ordinary commit.
    let mut reused = None;
    for _ in 0..MAX_ADVANCES {
        at += SimDuration::minutes(ADVANCE_EVERY_MINUTES);
        advance(&mut harness, store, at);
        let root = resource_root(&harness);
        let held = economy(&harness).resource_consumption_intents;
        reused = outcomes
            .iter()
            .filter(|key| !held.values().any(|intent| &intent.operation_key == *key))
            .find(|key| behind_the_line(&root, store, &Key::Outcome((*key).clone())))
            .cloned();
        if reused.is_some() {
            break;
        }
    }
    let reused = reused.unwrap_or_else(|| {
        panic!("after {MAX_ADVANCES} advances no archived outcome is behind the line")
    });

    // The control: a fresh key authorizes.
    let fresh = ResourceOperationKey::new("canwu.economy-reference:operation-key:g140-d1-fresh")
        .expect("operation key");
    let control = authorize(&mut harness, intent(&leg, fresh, "fresh"), 9_141, at);
    let state = economy(&harness);
    assert_eq!(
        state.outcomes[&control].rejection_code, None,
        "the control intent authorizes: {:?}",
        state.outcomes[&control].rejection_reason
    );

    // The reused key is the command's recorded refusal.
    let reuse_operation = authorize(
        &mut harness,
        intent(&leg, reused.clone(), "reused"),
        9_142,
        at,
    );
    let state = economy(&harness);
    let outcome = &state.outcomes[&reuse_operation];
    assert!(!outcome.applied, "the reused key's intent does not apply");
    assert_eq!(
        outcome.rejection_code.as_deref(),
        Some("idempotency_conflict"),
        "the reused key's intent is refused: {:?}",
        outcome.rejection_reason
    );
    assert!(
        !state
            .resource_consumption_intents
            .values()
            .any(|intent| intent.operation_key == reused),
        "the economy does not hold the refused intent"
    );
    // The run goes on: a later boundary settles.
    settle(&mut harness, at + SimDuration::minutes(1));
}
