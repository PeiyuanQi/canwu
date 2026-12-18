//! G-140 (resource archive horizon), design §11 test 20 (F, B1): a force
//! requisition externality that waits for a free economy outcome slot while
//! resource archive horizons pass keeps the resource records it reads, and
//! settles once a slot frees, with no failed boundary.
//!
//! The run is the grain harness under a resource archive horizon limit of
//! one hour. Its economy root starts with `K` synthetic sealed externality
//! outcomes and `max_operation_outcomes = K`, so every externality outcome
//! slot is full. `K` is the economy's hot operation outcome count after
//! month 5 of a canonical run of the same decisions, plus a margin, so the
//! economy's own operations up to month 5 still fit. The month 5
//! requisition's externality therefore waits in the force-supply root.
//!
//! The seeded outcomes are built by a test-only harness builder
//! (`GrainHarness::with_test_options`). The G-140 test runs confirmed that
//! they pass the economy's activation and validation, that the harness's
//! month 5 (whose own `FinalizeRequisition` is refused while the
//! externality waits) completes, and that an economy archive commit takes a
//! seeded outcome: this test passes in suites 1-3 (`g140-suites-1..3`).
//!
//! What it proves:
//! - while the slots are full, at least two resource horizon advances move
//!   the cut, the force-supply participant pins the waiting externality's
//!   resource records (holder `externality:…`), and every one of them that
//!   was archived is carried (a horizon commit's `carried` lists it), with
//!   no step refused;
//! - after a sweep of the resource archive, each is still found;
//! - an economy archive commit frees a slot, the externality settles, the
//!   saga finalizes, and the force-supply participant drops its
//!   `externality:…` pins.
//!
//! Why it fails on a wrong build: without the force-supply participant's
//! `externality:…` pins, the pin assertion fails, and a horizon step does
//! not carry those records (no other holder needs them once the intent is
//! answered elsewhere), so the carried count stays at zero and the sweep
//! deletes their only copies, which the lookup after the sweep then misses.
//! A horizon that failed a boundary on the waiting externality, or an
//! externality that could not settle after the wait, fails its `expect`.

use canwu_api::{
    BoundaryRequest, CommandEnvelope, CommandRequest, CommandRequestId, Issuer, KnowledgeHolderRef,
    PersonId, SimDuration, SimTime,
};
use canwu_economy_reference::{
    EconomyArchiveKeyV1, EconomyReferenceLimitsV1, EconomyReferenceStateV1, GrainDecision,
    GrainHarness, GrainHarnessTestOptions, economy_reference_state, enqueue_economy_archive,
    finalize_economy_archive_retention,
};
use canwu_force_supply_reference::{
    ForceCommandEnvelopeV1, ForceOperationId, ForceOperationV1, ForceSupplyReferenceLimitsV1,
    ForceSupplyRuntimeRecord, ForceSupplyStateV1, RequisitionSagaStage, force_supply_command,
    force_supply_runtime_reference,
};
use canwu_resource::{
    RESOURCE_ARCHIVE_PIN_ARCHIVE, ResourceArchiveHorizonLimitsV1,
    ResourceArchiveMaintenanceDispositionV1, ResourceArchiveMaintenanceReceiptV1,
    ResourceArchiveStepBudgetV1, ResourceArchiveStore, ResourceLimitsV1, ResourceRecordRefV1,
    ResourceState, ResourceTerminalRecordKeyV1 as Key,
};
use std::collections::{BTreeMap, BTreeSet};

/// The force-supply holder of the harness.
const FORCE_HOLDER: PersonId = PersonId::new(2);
/// Economy outcome slots above the canonical month 5 count.
const SLOT_MARGIN: usize = 8;
/// The minutes between two horizon advances; more than the horizon limit.
const ADVANCE_EVERY_MINUTES: i64 = 120;
/// The most advances the test opens before it gives up.
const MAX_ADVANCES: usize = 12;
/// The most steps one advance takes before it gives up.
const MAX_STEPS: usize = 64;
/// The most boundaries the test waits for the externality to settle.
const MAX_SETTLE_BOUNDARIES: usize = 8;

/// The decisions of months 1 to 5; month 5 requisitions for the force.
fn decisions() -> [GrainDecision; 5] {
    [
        GrainDecision::Balanced,
        GrainDecision::ReliefFirst,
        GrainDecision::Balanced,
        GrainDecision::ForceFirst,
        GrainDecision::RequisitionForForce,
    ]
}

fn economy(harness: &GrainHarness) -> EconomyReferenceStateV1 {
    economy_reference_state(harness.canwu())
        .expect("economy state")
        .expect("economy runtime")
        .1
}

fn force(harness: &GrainHarness) -> ForceSupplyStateV1 {
    harness
        .canwu()
        .typed_domain_record(&force_supply_runtime_reference())
        .expect("force runtime")
        .decode_payload::<ForceSupplyRuntimeRecord>()
        .expect("force state")
}

fn resource_root(harness: &GrainHarness) -> ResourceState {
    canwu_resource::resource_state(harness.canwu())
        .expect("resource state query")
        .expect("resource state")
        .1
}

fn cut_revision(harness: &GrainHarness) -> u64 {
    canwu_resource::resource_archive_horizon(harness.canwu())
        .expect("resource archive horizon query")
        .expect("a resource archive commit under the limit started the horizon")
        .cut_revision()
}

fn settle(harness: &mut GrainHarness, at: SimTime) {
    harness
        .canwu_mut()
        .settle_boundary(BoundaryRequest::at(at))
        .expect("the boundary settles");
}

/// Enqueues `prepared`, settles it at `at`, acknowledges its retention and
/// returns its receipt.
fn settle_resource_commit(
    harness: &mut GrainHarness,
    store: &dyn ResourceArchiveStore,
    prepared: &canwu_resource::PreparedResourceArchiveBatchV1,
    at: SimTime,
) -> ResourceArchiveMaintenanceReceiptV1 {
    let ingress = canwu_resource::enqueue_resource_archive(harness.canwu_mut(), prepared, store)
        .expect("enqueue the resource archive commit");
    settle(harness, at);
    let receipt = resource_root(harness)
        .archive_maintenance_receipts
        .values()
        .find(|receipt| receipt.retention_handle_id == ingress.retention_handle_id)
        .cloned()
        .expect("the commit's receipt");
    canwu_resource::finalize_resource_archive_retention(harness.canwu_mut(), store, &ingress)
        .expect("acknowledge the commit's retention");
    settle(harness, at);
    receipt
}

/// Opens one resource horizon advance at `at` and steps it, with the run's
/// own pins, until nothing is due; every step applies with no refusal.
/// Returns every key the advance carried.
fn advance(harness: &mut GrainHarness, store: &dyn ResourceArchiveStore, at: SimTime) -> Vec<Key> {
    settle(harness, at);
    let mut carried = Vec::new();
    let mut open = true;
    for step in 0..MAX_STEPS {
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
            return carried;
        };
        open = false;
        carried.extend(prepared.carried.iter().cloned());
        let receipt = settle_resource_commit(harness, store, &prepared, at);
        assert_eq!(
            (receipt.disposition, receipt.horizon_refusal),
            (ResourceArchiveMaintenanceDispositionV1::Applied, None),
            "horizon step {step} applies with no refusal"
        );
    }
    panic!("a horizon advance did not finish in {MAX_STEPS} steps");
}

/// The resource records the waiting externality reads: its outcome, its
/// source intent's leg, and the consumption its resource outcome names.
fn externality_keys(force: &ForceSupplyStateV1) -> BTreeSet<Key> {
    let externality = force
        .externality_intents
        .values()
        .next()
        .expect("the requisition's externality intent");
    let saga = &force.sagas[&externality.saga];
    let mut keys = BTreeSet::from([
        Key::Outcome(externality.operation_key.clone()),
        Key::AllocationLeg(force.intents[&saga.intent].allocation.id.clone()),
    ]);
    if let Some(ResourceRecordRefV1::Consumption(consumption)) =
        &externality.resource_outcome.result_ref
    {
        keys.insert(Key::Consumption(consumption.clone()));
    }
    keys
}

/// Whether the force-supply participant pins `key` for an externality.
fn pinned_for_an_externality(harness: &GrainHarness, key: &Key) -> bool {
    let pins = harness
        .canwu()
        .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
        .expect("resource archive pins");
    pins.pins
        .get(&canwu_resource::resource_archive_pin_key(key).expect("pin key"))
        .is_some_and(|holders| {
            holders.iter().any(|holder| {
                holder.plugin == canwu_force_supply_reference::PLUGIN_NAME
                    && holder.holder.starts_with("externality")
            })
        })
}

/// Whether the economy's slots are still full and the externality waits.
fn assert_waiting(harness: &GrainHarness, slots: usize) {
    let economy = economy(harness);
    assert_eq!(
        economy.externality_outcomes.len(),
        slots,
        "every slot is full"
    );
    let force = force(harness);
    let saga = force.sagas.values().next().expect("the requisition saga");
    assert_eq!(saga.stage, RequisitionSagaStage::ExternalityPending);
    assert!(saga.externality_outcome_source.is_none());
}

/// Design §11 test 20; see the file's documentation.
#[test]
#[allow(clippy::too_many_lines)]
fn a_force_externality_waiting_past_two_horizons_settles() {
    // K: the economy's hot operation outcomes after a canonical month 5.
    let mut canonical = GrainHarness::new().expect("canonical composition");
    for decision in decisions() {
        canonical.advance_month(decision).expect("canonical month");
    }
    let slots = economy(&canonical).outcomes.len().max(1) + SLOT_MARGIN;

    let mut harness = GrainHarness::with_test_options(
        EconomyReferenceLimitsV1 {
            max_operation_outcomes: slots,
            ..EconomyReferenceLimitsV1::canonical()
        },
        ForceSupplyReferenceLimitsV1::canonical(),
        &GrainHarnessTestOptions {
            resource_limits: Some(ResourceLimitsV1 {
                archive_horizon: Some(ResourceArchiveHorizonLimitsV1 {
                    min_age: SimDuration::minutes(60),
                }),
                ..ResourceLimitsV1::canonical()
            }),
            seeded_externality_outcomes: slots,
        },
    )
    .expect("composition with every externality slot full");
    let store = harness.resource_archive_store();
    let store = store.as_ref();
    // Month 5 runs as the harness drives it; its own finalize is refused
    // while the externality waits, and the test finalizes it below.
    for decision in decisions() {
        harness.advance_month(decision).expect("month");
    }
    assert_waiting(&harness, slots);
    let keys = externality_keys(&force(&harness));
    for key in &keys {
        assert!(
            pinned_for_an_externality(&harness, key),
            "the waiting externality pins {key:?}"
        );
    }

    // An ordinary commit archives every hot candidate, the externality's
    // records among them; those it took must be carried later.
    let mut at = harness.canwu().time() + SimDuration::minutes(1);
    settle(&mut harness, at);
    let root = resource_root(&harness);
    let limit = root
        .terminal_archive_candidates
        .len()
        .min(root.limits.max_archive_candidates);
    if limit > 0 {
        let prepared = root
            .prepare_resource_archive(limit, store)
            .expect("prepare an ordinary resource archive commit");
        let receipt = settle_resource_commit(&mut harness, store, &prepared, at);
        assert_eq!(
            receipt.disposition,
            ResourceArchiveMaintenanceDispositionV1::Applied
        );
    }
    let root = resource_root(&harness);
    let archived: BTreeSet<Key> = keys
        .iter()
        .filter(|&key| {
            canwu_resource::archived_resource_terminal_record(&root, store, key)
                .expect("resource archive lookup")
                .as_found()
                .is_some()
        })
        .cloned()
        .collect();
    assert!(
        !archived.is_empty(),
        "the externality reads archived resource records"
    );

    // Horizons pass while the slots stay full: at least two cut moves, and
    // every archived key carried.
    let mut counts: BTreeMap<Key, usize> = BTreeMap::new();
    let mut cut_moves = 0_usize;
    let mut done = false;
    for _ in 0..MAX_ADVANCES {
        at += SimDuration::minutes(ADVANCE_EVERY_MINUTES);
        let before = cut_revision(&harness);
        for key in advance(&mut harness, store, at) {
            *counts.entry(key).or_default() += 1;
        }
        if cut_revision(&harness) > before {
            cut_moves += 1;
        }
        assert_waiting(&harness, slots);
        if cut_moves >= 2
            && archived
                .iter()
                .all(|key| counts.get(key).copied().unwrap_or(0) >= 1)
        {
            done = true;
            break;
        }
    }
    assert!(
        done,
        "after {MAX_ADVANCES} advances the cut moved {cut_moves} times and the carried counts \
         are {counts:?}"
    );

    // A sweep leaves every one of them readable.
    harness
        .sweep_resource_archive()
        .expect("the resource archive sweep");
    let root = resource_root(&harness);
    for key in &archived {
        assert!(
            canwu_resource::archived_resource_terminal_record(&root, store, key)
                .expect("resource archive lookup after the sweep")
                .as_found()
                .is_some(),
            "{key:?} is found after the sweep"
        );
    }
    assert_waiting(&harness, slots);

    // An economy archive commit takes seeded outcomes, which the force-supply
    // root does not hold, and frees slots.
    let package_store = harness.archive_store();
    let prepared = economy(&harness)
        .prepare_economy_archive(
            canwu_force_supply_reference::MAX_PACKAGE_ARCHIVE_PAGE_ENTRIES,
            package_store.as_ref(),
            Some(&force(&harness)),
        )
        .expect("prepare an economy archive commit");
    assert!(
        prepared
            .selected
            .iter()
            .any(|key| matches!(key, EconomyArchiveKeyV1::ExternalityOutcome(_))),
        "the commit takes a seeded externality outcome"
    );
    let ingress = enqueue_economy_archive(harness.canwu_mut(), &prepared, package_store.as_ref())
        .expect("enqueue the economy archive commit");
    settle(&mut harness, at);
    finalize_economy_archive_retention(harness.canwu_mut(), package_store.as_ref(), &ingress)
        .expect("acknowledge the economy commit's retention");
    settle(&mut harness, at);
    assert!(economy(&harness).externality_outcomes.len() < slots);

    // The externality settles at a later boundary; none fails.
    let mut settled = false;
    for _ in 0..MAX_SETTLE_BOUNDARIES {
        settle(&mut harness, at);
        let force = force(&harness);
        let saga = force.sagas.values().next().expect("the requisition saga");
        if matches!(
            saga.stage,
            RequisitionSagaStage::ExternalityApplied | RequisitionSagaStage::ExternalityRejected
        ) {
            settled = true;
            break;
        }
    }
    assert!(settled, "the externality settles once a slot is free");
    let state = force(&harness);
    let saga = state
        .sagas
        .values()
        .next()
        .expect("the requisition saga")
        .clone();
    assert!(saga.externality_outcome_source.is_some());

    // The force-supply holder finalizes the saga.
    let operation_id =
        ForceOperationId::new("canwu.force-supply-reference:operation:g140-finalize")
            .expect("operation ID");
    let command = force_supply_command(&ForceCommandEnvelopeV1 {
        operation_id: operation_id.clone(),
        holder: KnowledgeHolderRef::Person(FORCE_HOLDER),
        expected_runtime_revision: state.revision,
        operation: ForceOperationV1::FinalizeRequisition {
            saga: saga.id.clone(),
        },
    })
    .expect("finalize command");
    let canwu = harness.canwu_mut();
    let revision = canwu.revision();
    canwu
        .enqueue_command(
            at,
            0,
            CommandRequest::new(
                CommandRequestId::new(9_140),
                revision,
                CommandEnvelope::new(Issuer::Actor(FORCE_HOLDER), command).at_time(at),
            ),
        )
        .expect("the finalize command queues");
    settle(&mut harness, at);
    settle(&mut harness, at);
    let state = force(&harness);
    assert!(
        state.outcomes[&operation_id].rejection_code.is_none(),
        "the saga finalizes: {:?}",
        state.outcomes[&operation_id].rejection_reason
    );
    assert!(
        state
            .sagas
            .get(&saga.id)
            .is_none_or(|saga| saga.stage == RequisitionSagaStage::Settled)
    );
    for key in &keys {
        assert!(
            !pinned_for_an_externality(&harness, key),
            "the answered externality no longer pins {key:?}"
        );
    }
}
