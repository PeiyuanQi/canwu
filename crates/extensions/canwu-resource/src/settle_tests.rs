//! Unit tests of the linear lifecycle settlement (G-142).
//!
//! The differential tests settle the same runs three ways: on the
//! per-operation path of 0.32.0 (a whole validation after every operation,
//! no record moved aside between packets, no requester index), on the path
//! every build takes, and on the fallback forced on valid input (the
//! per-operation path a failed fast attempt takes, with no index either,
//! G-146); the first and the last are reachable only through this crate's test
//! switch. They require byte-identical boundaries, events, and states: on
//! the canonical limits, on tight ones that refuse operations mid-boundary
//! for the hot outcome budget (`ArchiveBacklog`) and for the byte cap
//! (`RootLimit`), across a save and a restore between boundaries, and in a
//! boundary whose transfer and cancel packets read records its earlier
//! packets settled. The rule tests pin the rules of CM Design's rulings: a
//! broken invariant fails the boundary with the first operation that broke
//! it named, through exactly one fallback, on the route a debug build takes
//! and on the one a release build takes; the fallback diagnostics are the
//! run's own; and a later packet of a boundary reads a record an earlier
//! one settled as the old path does.
//!
//! Every comparison counts what each path did, so that none passes because
//! a path did not run: the old path validated every operation in full and
//! moved nothing aside, the new one moved records aside, took some back for
//! a later packet, checked limits only, and never fell back, and the forced
//! fallback named every operation and fell back once for each boundary it
//! settled. Each run's fallbacks are read from its own host diagnostics.
//!
//! The runs come from the shared G-140 fixture, included here so that its
//! types are this crate's own.

#[allow(
    dead_code,
    unreachable_pub,
    clippy::missing_panics_doc,
    clippy::must_use_candidate
)]
mod fixture {
    use crate as canwu_resource;
    include!("../tests/support_g140/mod.rs");
}

use crate::settle::SettlePath;
use crate::settle::switch::{
    Counts, Fault, counted, snapshot, with_fault, with_path, with_release_checks,
};
use crate::{
    CompletionLeaseActivationCertificateV1, CompletionLockedTargetV1, DemandStatus,
    PartialFulfillmentPolicy, RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC, ResourceAccount,
    ResourceAllocationLeg, ResourceAllocationRequestV1, ResourceCancelDemandRequestV1,
    ResourceCommandV1, ResourceDemand, ResourceDemandId, ResourceDemandSourcePolicyV1,
    ResourceLimitsV1, ResourceOperationRequestV1, ResourceOperationStatus, ResourceRevision,
    ResourceScopeId, ResourceSettleFallback, ResourceState, ResourceTieBreakKey,
    ResourceTransferId, ResourceTransferStartRequestV1, enqueue_resource_allocation,
    enqueue_resource_archive, finalize_resource_archive_retention, resource_command,
    resource_settle_fallback_count, resource_settle_fallbacks,
};
use canwu_api::{CompactedCanwu, SimDuration, SimTime};
use fixture::{
    CUSTODIAN, Fx, Host, OUTSIDER, SECOND, Store, account, activate, compact_run, days, holder,
    key, lease_of, limits, next_boundary, resource_revision, skips, unit, world,
};

/// `H`, in days: short, so that the runs draw a horizon line.
const H_DAYS: i64 = 30;

/// One fixed seed for every run.
const SEED: u64 = 142;

fn demand_id(name: &str) -> ResourceDemandId {
    ResourceDemandId::new(format!("g142:demand:{name}")).expect("demand id")
}

/// An open `Pooled` demand of `requester` for `requested`, due at the epoch.
fn demand(name: &str, requester: u64, quantity: u64, expires_at: SimTime) -> ResourceDemand {
    ResourceDemand {
        id: demand_id(name),
        revision: ResourceRevision::INITIAL,
        requester: holder(requester),
        source_policy: ResourceDemandSourcePolicyV1::Pooled,
        resource_revision: resource_revision(),
        unit_revision: unit(),
        requested: quantity,
        fulfilled: 0,
        minimum_useful: 1,
        partial_fulfillment: PartialFulfillmentPolicy::AcceptPartial,
        alternative_group: None,
        due_at: SimTime::EPOCH,
        expires_at,
        priority: 1,
        tie_break: ResourceTieBreakKey::new(format!("g142:tie:{name}")).expect("tie-break"),
        admitted_sequence: 0,
        protected_floor_policy: None,
        protection_override_class: None,
        status: DemandStatus::Open,
        rejection_reason: None,
    }
}

/// The fixture's world under a horizon of `H_DAYS`, with several demands
/// per requester: three of the second holder's, two of the outsider's (one
/// expiring at day 2), and one of the custodian's.
fn root() -> ResourceState {
    root_under(limits(Some(SimDuration::days(H_DAYS))))
}

/// [`root`] under `limits`.
fn root_under(limits: ResourceLimitsV1) -> ResourceState {
    let mut state = world(limits);
    let far = days(10 * 365);
    for demand in [
        demand("second:0", SECOND, 5, far),
        demand("second:1", SECOND, 7, far),
        demand("second:2", SECOND, 3, far),
        demand("outsider:0", OUTSIDER, 4, far),
        demand("outsider:1", OUTSIDER, 2, days(2)),
        demand("custodian:0", CUSTODIAN, 6, far),
    ] {
        state.install_demand(demand).expect("demand installs");
    }
    state
}

fn run() -> Fx<CompactedCanwu> {
    run_of(root())
}

fn run_of(root: ResourceState) -> Fx<CompactedCanwu> {
    let store = Store::default();
    Fx::new(compact_run(SEED, root, &store), store)
}

/// The canonical limits under a horizon of `H_DAYS`, with at most
/// `outcomes` hot operation outcomes and a byte cap of `max_state_bytes`
/// when given.
fn tight_limits(outcomes: Option<usize>, max_state_bytes: Option<usize>) -> ResourceLimitsV1 {
    let mut limits = limits(Some(SimDuration::days(H_DAYS)));
    if let Some(outcomes) = outcomes {
        limits.max_operation_outcomes = outcomes;
    }
    if let Some(bytes) = max_state_bytes {
        limits.max_state_bytes = bytes;
    }
    limits
}

/// The smallest byte cap under which an operation may leave the root at
/// `operation_bytes` bytes: an operation whose result is larger takes
/// `NoRoom(RootLimit)`.
fn cap_for(operation_bytes: usize) -> usize {
    let mut limits = ResourceLimitsV1::canonical();
    (operation_bytes..=operation_bytes * 2)
        .find(|&cap| {
            limits.max_state_bytes = cap;
            limits.operation_state_bytes() >= operation_bytes
        })
        .expect("a cap exists")
}

/// A byte cap whose operation room lies halfway between `below` and
/// `above` bytes, the root sizes after two consecutive operations: the
/// first fits, the second does not.
fn cap_between(below: usize, above: usize) -> usize {
    assert!(
        below < above,
        "the later operation grows the root: {below} then {above}"
    );
    cap_for(below + (above - below) / 2)
}

/// The resource root's persisted size, which the byte cap bounds.
fn root_bytes(fx: &Fx<CompactedCanwu>) -> usize {
    fx.state()
        .encoded_root_bytes()
        .expect("the root's size is measured")
}

fn recorded(fx: &Fx<CompactedCanwu>, name: &str) -> bool {
    fx.state().outcomes.contains_key(&key(name))
}

/// Requires that each path ran as it claims (see the module docs).
fn assert_paths_ran(old: &Counts, new: &Counts) {
    assert_eq!(old.seals, 0, "the old path moves nothing aside: {old:?}");
    assert!(
        old.full > 0 && old.limits == 0 && old.named == 0,
        "the old path validates every operation in full: {old:?}"
    );
    assert!(new.seals > 0, "the new path moves records aside: {new:?}");
    assert!(
        new.take_backs > 0,
        "a later packet takes a record back: {new:?}"
    );
    assert!(
        new.limits > 0 && new.named == 0,
        "the new path checks limits only: {new:?}"
    );
    assert_eq!(
        log_rollbacks(old),
        0,
        "the old path takes operations back by a copy only: {old:?}"
    );
}

/// The operations the undo log took back, over its three routes (G-144).
fn log_rollbacks(counts: &Counts) -> u64 {
    counts.log_rollbacks_apply + counts.log_rollbacks_room + counts.log_rollbacks_limit
}

/// Requires that neither run fell back: each run's own count is zero.
fn assert_never_fell_back(old: &Trace, new: &Trace) {
    for trace in [old, new] {
        assert_eq!(
            trace.fallback_count, 0,
            "valid input never falls back: {:?}",
            trace.fallbacks
        );
        assert_eq!(
            trace.tally_mismatches, 0,
            "valid input never finds the reservation tally off (G-145)"
        );
        assert_eq!(
            trace.index_mismatches, 0,
            "valid input never finds the requester index off (G-146)"
        );
    }
}

/// Requires that the forced fallback ran as it claims: every operation
/// named and validated in full, nothing moved aside, and fallbacks of its
/// own run, none of which failed.
fn assert_named_ran(named: &Counts, trace: &Trace) {
    assert!(
        named.named > 0 && named.limits == 0,
        "the forced fallback names every operation: {named:?}"
    );
    assert_eq!(
        named.seals, 0,
        "the fallback moves nothing aside: {named:?}"
    );
    assert_eq!(
        log_rollbacks(named),
        0,
        "the fallback takes operations back by a copy only: {named:?}"
    );
    assert!(trace.fallback_count > 0, "the fallback was forced");
    assert!(
        trace
            .fallbacks
            .iter()
            .all(|fallback| fallback.failure.is_none() && fallback.fast_attempt.contains("forced")),
        "every forced fallback settled: {:?}",
        trace.fallbacks
    );
}

/// `revision` advanced `steps` times.
fn plus(revision: ResourceRevision, steps: u64) -> ResourceRevision {
    (0..steps).fold(revision, |revision, _| {
        revision.next().expect("revision advances")
    })
}

/// Queues one allocation pass of `requester` under `name`, due at the run's
/// time, naming `expected` as the state revision it settles at.
fn pass(
    fx: &mut Fx<CompactedCanwu>,
    requester: u64,
    name: &str,
    expected: ResourceRevision,
    candidate_limit: usize,
) -> ResourceAllocationRequestV1 {
    let at = fx.now();
    pass_at(fx, at, requester, name, expected, candidate_limit)
}

/// [`pass`], due at `at`.
fn pass_at(
    fx: &mut Fx<CompactedCanwu>,
    at: SimTime,
    requester: u64,
    name: &str,
    expected: ResourceRevision,
    candidate_limit: usize,
) -> ResourceAllocationRequestV1 {
    let request = ResourceAllocationRequestV1 {
        operation_key: key(name),
        expected_state_revision: expected,
        at,
        candidate_limit,
    };
    enqueue_resource_allocation(&mut fx.run, at, &holder(requester), &request)
        .expect("allocation enqueues");
    request
}

/// Queues a cancel of demand `name` by its requester, under `operation`,
/// behind `ahead` commands of the same boundary. A tracked command is
/// admitted at the start of the next boundary, which queues its packet at
/// the same instant: the packet settles in the boundary after that one
/// ([`Trace::settle_commands`]).
fn cancel(fx: &mut Fx<CompactedCanwu>, requester: u64, name: &str, operation: &str, ahead: u64) {
    let at = fx.now();
    cancel_at(fx, at, requester, name, operation, ahead);
}

/// [`cancel`], due at `at`.
fn cancel_at(
    fx: &mut Fx<CompactedCanwu>,
    at: SimTime,
    requester: u64,
    name: &str,
    operation: &str,
    ahead: u64,
) {
    let revision = fx
        .state()
        .demands
        .get(&demand_id(name))
        .map_or(ResourceRevision::INITIAL, |demand| demand.revision);
    fx.enqueue_command_ahead(
        requester,
        at,
        resource_command(&ResourceCommandV1 {
            subject: holder(requester),
            request: ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
                operation_key: key(operation),
                demand: demand_id(name),
                expected_demand_revision: revision,
            }),
        })
        .expect("resource command"),
        ahead,
    );
}

/// What one run leaves that must be byte-identical on both paths.
#[derive(Debug, Default, Eq, PartialEq)]
struct Trace {
    /// Each boundary's receipt and the run's head hash after it.
    boundaries: Vec<String>,
    /// The root's canonical encoding and the run's state hash at points
    /// along the run.
    states: Vec<String>,
    /// The statuses of the hot outcomes at points along the run.
    statuses: Vec<(String, ResourceOperationStatus)>,
    /// Every event of the run.
    events: String,
    /// The resource skip traces of the run.
    skips: Vec<String>,
    /// The run's own fallback count and its latest fallbacks, from its host
    /// diagnostics; not compared between paths.
    fallback_count: u64,
    fallbacks: Vec<ResourceSettleFallback>,
    /// The run's own reservation tally mismatches (G-145), from its host
    /// diagnostics; not compared between paths.
    tally_mismatches: u64,
    /// The same for its requester index mismatches (G-146).
    index_mismatches: u64,
    /// Requester index reads, in the scenario's boundary that settles the
    /// day-2 cancels and the pass behind them, for a requester a demand of
    /// which left the index earlier in that boundary; not compared between
    /// paths (neither the old path nor the forced fallback keeps an index).
    index_reads_after_forget: u64,
}

impl Trace {
    fn settle(&mut self, fx: &mut Fx<CompactedCanwu>, at: SimTime) {
        let receipt = fx.settle_at(at);
        self.boundaries.push(format!(
            "{}|{:?}",
            serde_json::to_string(&receipt).expect("receipt encodes"),
            fx.run.head_hash()
        ));
    }

    /// Settles the boundary at `at` that admits the queued tracked
    /// commands (and settles the canonical ingress queued beside them),
    /// then the boundary at the same instant in which the commands' packets
    /// settle, in their order of admission.
    fn settle_commands(&mut self, fx: &mut Fx<CompactedCanwu>, at: SimTime) {
        self.settle(fx, at);
        self.settle(fx, at);
    }

    fn note_state(&mut self, fx: &Fx<CompactedCanwu>) {
        let state = fx.state();
        self.states.push(format!(
            "{}|{}",
            serde_json::to_string(&state).expect("state encodes"),
            fx.run.state_hash()
        ));
        self.statuses.extend(
            state
                .outcomes
                .values()
                .map(|outcome| (outcome.operation_key.as_str().to_owned(), outcome.status)),
        );
    }

    fn finish(mut self, fx: &Fx<CompactedCanwu>) -> Self {
        self.note_state(fx);
        self.events = serde_json::to_string(fx.run.all_events()).expect("events encode");
        self.skips = skips(fx.run.all_events())
            .iter()
            .map(|skip| format!("{skip:?}"))
            .collect();
        let diagnostics = fx.run.plugin_host_diagnostics();
        self.fallback_count = resource_settle_fallback_count(diagnostics);
        self.tally_mismatches = diagnostics.count(
            crate::PLUGIN_NAME,
            crate::settle::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC,
        );
        self.index_mismatches = diagnostics.count(
            crate::PLUGIN_NAME,
            crate::RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC,
        );
        self.fallbacks = resource_settle_fallbacks(diagnostics);
        self
    }
}

/// The differential scenario, on one path.
#[allow(clippy::too_many_lines)]
fn scenario(path: SettlePath) -> Trace {
    with_path(path, || {
        let mut fx = run();
        let mut trace = Trace::default();

        // Day 1, one boundary: accepted and rejected passes of requesters
        // with several demands each, a resend of a pass an earlier packet
        // settled, and another request under a key an earlier packet took.
        // Each recorded outcome advances the state revision by one.
        fx.settle_at(days(1));
        let revision = fx.state().state_revision;
        pass(&mut fx, SECOND, "g142:pass:a", revision, 3);
        pass(&mut fx, OUTSIDER, "g142:pass:b", plus(revision, 9), 2);
        let accepted = pass(&mut fx, OUTSIDER, "g142:pass:c", plus(revision, 2), 2);
        let at = fx.now();
        enqueue_resource_allocation(&mut fx.run, at, &holder(OUTSIDER), &accepted)
            .expect("the resend enqueues");
        pass(&mut fx, CUSTODIAN, "g142:pass:a", plus(revision, 3), 1);
        pass(&mut fx, CUSTODIAN, "g142:pass:d", plus(revision, 3), 1);
        for index in 0..6 {
            pass(
                &mut fx,
                SECOND,
                &format!("g142:pass:stale:{index}"),
                plus(revision, 100),
                3,
            );
        }
        trace.settle(&mut fx, days(1));
        trace.note_state(&fx);

        // Day 2, queued from day 1 for day 2. The first boundary at day 2
        // sweeps the outsider's second demand, which expires at its instant,
        // beside a pass of the outsider, and admits two cancels of the second
        // holder of a demand an earlier boundary reserved for. The next
        // boundary at that instant settles the cancels' packets, the second
        // reading the record the first settled, and behind them a pass of the
        // second holder, which reads its demands after the first cancel moved
        // one aside.
        let day2 = days(2);
        cancel_at(&mut fx, day2, SECOND, "second:1", "g142:cancel:a", 0);
        cancel_at(&mut fx, day2, SECOND, "second:1", "g142:cancel:b", 1);
        let revision = fx.state().state_revision;
        pass_at(&mut fx, day2, OUTSIDER, "g142:pass:f", revision, 2);
        trace.settle(&mut fx, day2);
        let revision = fx.state().state_revision;
        pass(&mut fx, SECOND, "g142:pass:e", plus(revision, 2), 3);
        let reads = snapshot().index_reads_after_forget;
        trace.settle(&mut fx, day2);
        trace.index_reads_after_forget = snapshot().index_reads_after_forget - reads;
        trace.note_state(&fx);

        // Day 3: an archive commit settles in the same boundary as passes
        // queued behind it, which move records aside only after it.
        fx.settle_at(days(3));
        let hot = fx.state();
        let prepared = hot
            .prepare_resource_archive(
                hot.terminal_archive_candidates
                    .len()
                    .min(fx.candidate_limit),
                &fx.store,
            )
            .expect("prepare a commit");
        let receipt = enqueue_resource_archive(&mut fx.run, &prepared, &fx.store)
            .expect("the commit enqueues");
        let revision = fx.state().state_revision;
        pass(&mut fx, CUSTODIAN, "g142:pass:g", plus(revision, 1), 1);
        pass(&mut fx, SECOND, "g142:pass:h", plus(revision, 50), 3);
        trace.settle(&mut fx, days(3));
        finalize_resource_archive_retention(&mut fx.run, &fx.store, &receipt)
            .expect("the retention finalizes");
        trace.settle(&mut fx, days(3));
        fx.commit_all();
        trace.note_state(&fx);

        // Day 4, with the horizon in force over an archived window: a resend
        // of an archived pass, another request under an archived key, and
        // fresh passes.
        fx.settle_at(days(4));
        let at = fx.now();
        enqueue_resource_allocation(&mut fx.run, at, &holder(OUTSIDER), &accepted)
            .expect("the archived resend enqueues");
        let revision = fx.state().state_revision;
        pass(&mut fx, SECOND, "g142:pass:a", plus(revision, 7), 3);
        pass(&mut fx, SECOND, "g142:pass:i", revision, 3);
        pass(&mut fx, OUTSIDER, "g142:pass:j", plus(revision, 1), 2);
        trace.settle(&mut fx, days(4));
        fx.commit_all();
        trace.note_state(&fx);

        // Past H: a horizon line is drawn and pruned, and passes settle
        // across the boundaries after it.
        fx.settle_at(days(H_DAYS + 10));
        fx.advance(None);
        fx.prune_all();
        for (offset, name) in [(0_i64, "g142:pass:k"), (1, "g142:pass:l")] {
            let at = days(H_DAYS + 11 + offset);
            fx.settle_at(at);
            let revision = fx.state().state_revision;
            pass(&mut fx, SECOND, name, revision, 3);
            pass(&mut fx, CUSTODIAN, &format!("{name}:stale"), revision, 1);
            trace.settle(&mut fx, at);
        }
        trace.finish(&fx)
    })
}

#[test]
fn the_linear_settlement_settles_every_boundary_as_the_old_path_does() {
    let (old, old_counts) = counted(|| scenario(SettlePath::Old));
    let (new, new_counts) = counted(|| scenario(SettlePath::Fast));
    let (named, named_counts) = counted(|| scenario(SettlePath::Named));
    assert_paths_ran(&old_counts, &new_counts);
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_same(&old, &named);
    // The scenario exercises what it claims, on both paths.
    for (status, label) in [
        (ResourceOperationStatus::Applied, "accepted"),
        (ResourceOperationStatus::Rejected, "rejected"),
    ] {
        assert!(
            new.statuses.iter().any(|(_, settled)| *settled == status),
            "the scenario settles {label} passes"
        );
    }
    assert!(
        new.skips
            .iter()
            .any(|skip| skip.contains("OperationKeyTaken")),
        "the scenario reuses a taken key: {:?}",
        new.skips
    );
    // Day 2: the pass beside the expiry, the first cancel, and the pass
    // behind the cancels' packets all apply, and that pass reads the
    // requester index after the first cancel moved its requester's demand
    // aside in the same boundary.
    for name in ["g142:pass:e", "g142:pass:f", "g142:cancel:a"] {
        assert!(
            new.statuses
                .iter()
                .any(|(key, status)| key == name && *status == ResourceOperationStatus::Applied),
            "{name}: {:?}",
            new.statuses
        );
    }
    // G-144: the fast path took the rejected passes back on its undo log.
    assert!(
        new_counts.log_rollbacks_apply > 0,
        "the undo log takes rejections back: {new_counts:?}"
    );
    assert_eq!(
        old.index_reads_after_forget, 0,
        "the old path keeps no index"
    );
    assert!(
        new.index_reads_after_forget > 0,
        "the pass behind the cancels reads the requester index after a demand left it: {new_counts:?}"
    );
    assert_eq!(
        old.boundaries, new.boundaries,
        "boundary receipts and hashes"
    );
    assert_eq!(old.statuses, new.statuses, "recorded outcomes");
    assert_eq!(old.skips, new.skips, "skip traces");
    assert_eq!(old.states, new.states, "root encodings and state hashes");
    assert_eq!(old.events, new.events, "events");
}

/// Boundaries in which a later packet reads what an earlier packet of the
/// same boundary settled: one with a resend of a settled pass and another
/// request under its key, which admits two cancels of one demand; and the
/// next one at that instant, in which the cancels' packets settle, the
/// second reading the demand the first cancelled.
fn same_boundary_reads(path: SettlePath) -> (Trace, ResourceState) {
    with_path(path, || {
        let mut fx = run();
        let mut trace = Trace::default();
        fx.settle_at(days(1));
        let revision = fx.state().state_revision;
        let first = pass(&mut fx, SECOND, "g142:read:first", revision, 3);
        let at = fx.now();
        enqueue_resource_allocation(&mut fx.run, at, &holder(SECOND), &first)
            .expect("the resend enqueues");
        pass(&mut fx, OUTSIDER, "g142:read:first", plus(revision, 1), 2);
        cancel(&mut fx, CUSTODIAN, "custodian:0", "g142:read:cancel:a", 0);
        cancel(&mut fx, CUSTODIAN, "custodian:0", "g142:read:cancel:b", 1);
        trace.settle_commands(&mut fx, days(1));
        let state = fx.state();
        (trace.finish(&fx), state)
    })
}

#[test]
fn a_later_packet_reads_a_record_an_earlier_packet_of_its_boundary_settled() {
    let ((old, old_state), old_counts) = counted(|| same_boundary_reads(SettlePath::Old));
    let ((new, new_state), new_counts) = counted(|| same_boundary_reads(SettlePath::Fast));
    let ((named, named_state), named_counts) = counted(|| same_boundary_reads(SettlePath::Named));
    assert_paths_ran(&old_counts, &new_counts);
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_same(&old, &new);
    assert_same(&old, &named);
    assert_eq!(
        old_state, named_state,
        "the same root on the forced fallback"
    );
    // One outcome under the reused key, the first request's; the resend
    // left nothing, and the other request under the key was skipped.
    let first = &new_state.outcomes[&key("g142:read:first")];
    assert_eq!(first, &old_state.outcomes[&key("g142:read:first")]);
    let taken = new
        .skips
        .iter()
        .filter(|skip| skip.contains("OperationKeyTaken"))
        .count();
    assert_eq!(taken, 1, "{:?}", new.skips);
    // The second cancel read the demand the first one ended.
    let first_cancel = &new_state.outcomes[&key("g142:read:cancel:a")];
    let second_cancel = &new_state.outcomes[&key("g142:read:cancel:b")];
    assert_eq!(first_cancel.status, ResourceOperationStatus::Applied);
    assert_eq!(second_cancel.status, ResourceOperationStatus::Rejected);
    assert_eq!(
        second_cancel,
        &old_state.outcomes[&key("g142:read:cancel:b")]
    );
}

/// The most hot operation outcomes of the backlog scenario.
const TIGHT_OUTCOMES: usize = 4;

/// The differential scenario under a hot outcome budget of
/// `TIGHT_OUTCOMES`, on one path: a boundary whose later passes find the
/// budget full (`ArchiveBacklog`), with a resend after those refusals that
/// reads a record an earlier packet of the boundary settled, then an
/// archive commit that makes room for the passes behind it in its boundary.
fn backlog_scenario(path: SettlePath) -> Trace {
    with_path(path, || {
        let mut fx = run_of(root_under(tight_limits(Some(TIGHT_OUTCOMES), None)));
        let mut trace = Trace::default();

        // Day 1: one accepted pass and five rejected ones, six outcomes
        // for a budget of four.
        fx.settle_at(days(1));
        let revision = fx.state().state_revision;
        let accepted = pass(&mut fx, SECOND, "g142:backlog:a", revision, 3);
        for (index, requester) in [OUTSIDER, CUSTODIAN, SECOND, OUTSIDER, CUSTODIAN]
            .into_iter()
            .enumerate()
        {
            pass(
                &mut fx,
                requester,
                &format!("g142:backlog:stale:{index}"),
                plus(revision, 100),
                2,
            );
        }
        let at = fx.now();
        enqueue_resource_allocation(&mut fx.run, at, &holder(SECOND), &accepted)
            .expect("the resend enqueues");
        trace.settle(&mut fx, days(1));
        trace.note_state(&fx);

        // Day 3: an archive commit, and passes queued behind it.
        fx.settle_at(days(3));
        let hot = fx.state();
        let prepared = hot
            .prepare_resource_archive(
                hot.terminal_archive_candidates
                    .len()
                    .min(fx.candidate_limit),
                &fx.store,
            )
            .expect("prepare a commit");
        let receipt = enqueue_resource_archive(&mut fx.run, &prepared, &fx.store)
            .expect("the commit enqueues");
        let revision = fx.state().state_revision;
        pass(
            &mut fx,
            CUSTODIAN,
            "g142:backlog:after:a",
            plus(revision, 1),
            1,
        );
        pass(
            &mut fx,
            OUTSIDER,
            "g142:backlog:after:b",
            plus(revision, 100),
            2,
        );
        trace.settle(&mut fx, days(3));
        finalize_resource_archive_retention(&mut fx.run, &fx.store, &receipt)
            .expect("the retention finalizes");
        trace.settle(&mut fx, days(3));
        fx.commit_all();
        trace.finish(&fx)
    })
}

/// Requires two runs of one scenario to be byte-identical.
fn assert_same(old: &Trace, new: &Trace) {
    assert_eq!(
        old.boundaries, new.boundaries,
        "boundary receipts and hashes"
    );
    assert_eq!(old.statuses, new.statuses, "recorded outcomes");
    assert_eq!(old.skips, new.skips, "skip traces");
    assert_eq!(old.states, new.states, "root encodings and state hashes");
    assert_eq!(old.events, new.events, "events");
}

#[test]
fn the_linear_settlement_refuses_for_a_full_outcome_budget_as_the_old_path_does() {
    let (old, old_counts) = counted(|| backlog_scenario(SettlePath::Old));
    let (new, new_counts) = counted(|| backlog_scenario(SettlePath::Fast));
    let (named, named_counts) = counted(|| backlog_scenario(SettlePath::Named));
    assert_paths_ran(&old_counts, &new_counts);
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_same(&old, &named);
    assert!(
        old.skips.iter().any(|skip| skip.contains("ArchiveBacklog")),
        "the budget refuses a pass mid-boundary: {:?}",
        old.skips
    );
    assert!(
        old.statuses
            .iter()
            .any(|(_, status)| *status == ResourceOperationStatus::Applied),
        "the scenario applies a pass"
    );
    assert_same(&old, &new);
}

/// The passes of the byte cap scenario's boundary.
const CAP_PASSES: usize = 8;

/// The first pass of the byte cap scenario's boundary that the cap refuses.
const CAP_AT: usize = 4;

/// Queues the first `count` passes of the byte cap scenario's boundary: an
/// accepted pass of the second holder, then rejected passes of every
/// requester, each recording an outcome of the same size. Returns the
/// accepted pass.
fn queue_cap_passes(fx: &mut Fx<CompactedCanwu>, count: usize) -> ResourceAllocationRequestV1 {
    let revision = fx.state().state_revision;
    let first = pass(fx, SECOND, "g142:cap:0", revision, 3);
    for index in 1..count {
        let requester = [OUTSIDER, CUSTODIAN, SECOND][index % 3];
        pass(
            fx,
            requester,
            &format!("g142:cap:{index}"),
            plus(revision, 100),
            2,
        );
    }
    first
}

/// The root's size after one boundary of the first `count` passes of the
/// byte cap scenario, on the old path, under the canonical cap.
fn cap_probe(count: usize) -> usize {
    with_path(SettlePath::Old, || {
        let mut fx = run();
        fx.settle_at(days(1));
        queue_cap_passes(&mut fx, count);
        fx.settle_at(days(1));
        root_bytes(&fx)
    })
}

/// The differential scenario under the byte cap `cap`, on one path: one
/// boundary whose passes from `CAP_AT` on do not fit (`RootLimit`), each
/// taken back, then a resend of its first pass, which reads the record that
/// pass settled.
fn byte_cap_scenario(path: SettlePath, cap: usize) -> Trace {
    with_path(path, || {
        let mut fx = run_of(root_under(tight_limits(None, Some(cap))));
        let mut trace = Trace::default();
        fx.settle_at(days(1));
        let first = queue_cap_passes(&mut fx, CAP_PASSES);
        let at = fx.now();
        enqueue_resource_allocation(&mut fx.run, at, &holder(SECOND), &first)
            .expect("the resend enqueues");
        trace.settle(&mut fx, days(1));
        trace.finish(&fx)
    })
}

#[test]
fn the_linear_settlement_refuses_at_the_byte_cap_as_the_old_path_does() {
    let cap = cap_between(cap_probe(CAP_AT), cap_probe(CAP_AT + 1));
    let (old, old_counts) = counted(|| byte_cap_scenario(SettlePath::Old, cap));
    let (new, new_counts) = counted(|| byte_cap_scenario(SettlePath::Fast, cap));
    let (named, named_counts) = counted(|| byte_cap_scenario(SettlePath::Named, cap));
    assert_paths_ran(&old_counts, &new_counts);
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_same(&old, &named);
    // The cap falls mid-boundary, where it was measured to.
    let settled = |name: String| old.statuses.iter().any(|(key, _)| *key == name);
    assert!(
        settled(format!("g142:cap:{}", CAP_AT - 1)) && !settled(format!("g142:cap:{CAP_AT}")),
        "the cap {cap} refuses pass {CAP_AT} first: {:?}",
        old.statuses
    );
    assert!(
        old.skips.iter().any(|skip| skip.contains("RootLimit")),
        "the cap refuses passes: {:?}",
        old.skips
    );
    assert_same(&old, &new);
}

/// The passes of the broken boundary: requester, operation, and candidate
/// limit. The second breaks the invariant.
const BROKEN: [(u64, &str, usize); 3] = [
    (SECOND, "g142:fault:first", 3),
    (OUTSIDER, "g142:fault:second", 2),
    (CUSTODIAN, "g142:fault:third", 1),
];

/// Queues the first `count` passes of the broken boundary.
fn queue_broken(fx: &mut Fx<CompactedCanwu>, count: usize) {
    let revision = fx.state().state_revision;
    for (ahead, (requester, name, candidate_limit)) in (0_u64..).zip(BROKEN.into_iter().take(count))
    {
        pass(fx, requester, name, plus(revision, ahead), candidate_limit);
    }
}

/// The root's size after one boundary of the first `count` passes of the
/// broken boundary, on the old path, with no fault.
fn broken_probe(count: usize) -> usize {
    with_path(SettlePath::Old, || {
        let mut fx = run();
        fx.settle_at(days(1));
        queue_broken(&mut fx, count);
        fx.settle_at(days(1));
        root_bytes(&fx)
    })
}

/// What one settlement of the broken boundary left: its error, what its
/// settlements did, and its run's own fallback count and fallbacks.
struct Broken {
    error: String,
    counts: Counts,
    fallback_count: u64,
    fallbacks: Vec<ResourceSettleFallback>,
}

/// The broken boundary on `path`, with `fault` armed for its second pass
/// and under the byte cap `cap` when given; with `release`, the fast attempt
/// takes the route a release build takes (no whole validation until the end
/// of the boundary).
fn broken_boundary(path: SettlePath, release: bool, fault: Fault, cap: Option<usize>) -> Broken {
    let ((error, fallback_count, fallbacks), counts) = counted(|| {
        with_path(path, || {
            with_release_checks(release, || {
                with_fault(key("g142:fault:second"), fault, || {
                    let mut fx = run_of(root_under(tight_limits(None, cap)));
                    fx.settle_at(days(1));
                    queue_broken(&mut fx, BROKEN.len());
                    let error = fx
                        .try_settle_at(days(1))
                        .expect_err("a broken invariant fails the boundary");
                    // A failed boundary keeps the fallback its system left.
                    let diagnostics = fx.run.plugin_host_diagnostics();
                    (
                        format!("{error:?}"),
                        resource_settle_fallback_count(diagnostics),
                        resource_settle_fallbacks(diagnostics),
                    )
                })
            })
        })
    });
    Broken {
        error,
        counts,
        fallback_count,
        fallbacks,
    }
}

/// Requires the broken boundary to fail on both paths with the invariant's
/// own message, `invariant`, the new path naming the second pass only,
/// through exactly one fallback of its own run, on the route a debug build
/// takes and on the one a release build takes.
///
/// Both routes guard the fallback: a debug build's fast attempt ends at the
/// second pass's own whole validation, a release build's at the end of the
/// boundary, after the records moved aside were taken back. A fallback that
/// ran only for one of those two failures, or an end validation that did
/// not take the records back first (B1: the forged outcome is a record
/// moved aside), fails one of the routes here.
fn assert_names_the_second_pass(fault: Fault, cap: Option<usize>, invariant: &str) {
    // The old path fails at the operation, as before, and never falls
    // back.
    let old = broken_boundary(SettlePath::Old, false, fault, cap);
    assert!(
        old.error.contains(invariant),
        "the old path fails: {}",
        old.error
    );
    assert_eq!(old.fallback_count, 0, "{:?}", old.fallbacks);
    for release in [false, true] {
        let route = if release { "release" } else { "debug" };
        // The new path's fast attempt fails, and the boundary settles again
        // on the per-operation path from its start, which names the
        // operation.
        let new = broken_boundary(SettlePath::Fast, release, fault, cap);
        let error = &new.error;
        assert!(
            error.contains("resource operation `g142:fault:second` broke a resource invariant"),
            "{route}: the failure names the operation: {error}"
        );
        assert!(
            error.contains(invariant),
            "{route}: the failure keeps the invariant's own message: {error}"
        );
        assert!(
            !error.contains("g142:fault:first") && !error.contains("g142:fault:third"),
            "{route}: only the operation that broke it is named: {error}"
        );
        assert!(
            new.counts.named > 0,
            "{route}: the fallback validates in full"
        );
        // Exactly one fallback, the run's own, which the host reads.
        assert_eq!(new.fallback_count, 1, "{route}: {:?}", new.fallbacks);
        assert_eq!(new.fallbacks.len(), 1, "{route}: {:?}", new.fallbacks);
        let fallback = &new.fallbacks[0];
        assert!(
            fallback
                .failure
                .as_deref()
                .is_some_and(|failure| failure.contains("`g142:fault:second`")),
            "{route}: {fallback:?}"
        );
        // The fast attempt names no operation; it carries the invariant.
        assert!(
            !fallback.fast_attempt.contains("resource operation `")
                && fallback.fast_attempt.contains(invariant),
            "{route}: {fallback:?}"
        );
    }
}

#[test]
fn a_broken_invariant_fails_the_boundary_naming_the_first_operation_that_broke_it() {
    // A break in the live root.
    assert_names_the_second_pass(
        Fault::DanglingDirtyDemand,
        None,
        "dirty indexes differ from hot state",
    );
    // A break in the operation's own outcome, a record that moves aside
    // after its packet: the end validation takes it back first.
    assert_names_the_second_pass(Fault::ForgedOutcomeDigest, None, "digest");
}

#[test]
fn a_broken_invariant_fails_the_boundary_naming_its_operation_when_a_later_one_meets_the_cap() {
    // The cap refuses the third pass when nothing is broken.
    let cap = cap_between(broken_probe(2), broken_probe(3));
    let (second, third, refusals) = with_path(SettlePath::Old, || {
        let mut fx = run_of(root_under(tight_limits(None, Some(cap))));
        fx.settle_at(days(1));
        queue_broken(&mut fx, BROKEN.len());
        fx.settle_at(days(1));
        (
            recorded(&fx, "g142:fault:second"),
            recorded(&fx, "g142:fault:third"),
            skips(fx.run.all_events())
                .iter()
                .map(|skip| format!("{skip:?}"))
                .collect::<Vec<_>>(),
        )
    });
    assert!(
        second && !third && refusals.iter().any(|skip| skip.contains("RootLimit")),
        "the cap {cap} refuses the third pass: {refusals:?}"
    );
    // With the second broken, the third pass's limit check fails in a
    // release build and its whole validation reports the second's break:
    // the fallback still names the second.
    assert_names_the_second_pass(
        Fault::DanglingDirtyDemand,
        Some(cap),
        "dirty indexes differ from hot state",
    );
}

#[test]
fn the_fallback_diagnostics_are_the_runs_own_and_never_saved() {
    with_fault(key("g142:fault:second"), Fault::DanglingDirtyDemand, || {
        // Two runs on one thread: one breaks an invariant, the other
        // settles valid input in the same stretch.
        let mut broken = run();
        let mut valid = run();
        broken.settle_at(days(1));
        valid.settle_at(days(1));
        queue_broken(&mut broken, BROKEN.len());
        let revision = valid.state().state_revision;
        pass(&mut valid, SECOND, "g142:own:pass", revision, 3);
        broken
            .try_settle_at(days(1))
            .expect_err("a broken invariant fails the boundary");
        valid.settle_at(days(1));
        let count = |fx: &Fx<CompactedCanwu>| {
            resource_settle_fallback_count(fx.run.plugin_host_diagnostics())
        };
        assert_eq!(count(&broken), 1, "the broken run's own fallback");
        assert_eq!(count(&valid), 0, "the valid run sees none");
        assert!(valid.run.plugin_host_diagnostics().is_empty());
        // The diagnostic names its plugin and its boundary.
        let diagnostic = broken
            .run
            .plugin_host_diagnostics()
            .recent()
            .next()
            .expect("the broken run's diagnostic");
        assert_eq!(diagnostic.plugin, crate::PLUGIN_NAME);
        assert_eq!(diagnostic.name, RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC);
        assert!(diagnostic.boundary_id.is_some(), "{diagnostic:?}");
        // A fork starts with none, and so does a restore of a save.
        assert!(broken.run.fork().plugin_host_diagnostics().is_empty());
        let save = broken.save();
        let restored = save.restore(&broken.store).expect("the save restores");
        assert!(restored.plugin_host_diagnostics().is_empty());
        assert_eq!(count(&broken), 1, "the saved run keeps its own");
    });
}

/// The custodian's leg for its demand `name`.
fn leg_of(state: &ResourceState, name: &str) -> ResourceAllocationLeg {
    state
        .allocation_legs
        .values()
        .find(|leg| leg.demand == demand_id(name))
        .cloned()
        .unwrap_or_else(|| panic!("the custodian's demand {name} holds a leg"))
}

/// Queues the custodian's transfer `transfer` of `leg` to its account
/// `dest` under `operation`, behind `ahead` commands of the same boundary.
fn begin_transfer(
    fx: &mut Fx<CompactedCanwu>,
    leg: &ResourceAllocationLeg,
    operation: &str,
    transfer: &str,
    expected_account_revision: ResourceRevision,
    certificate: &CompletionLeaseActivationCertificateV1,
    ahead: u64,
) {
    let at = fx.now();
    let request = ResourceOperationRequestV1::BeginTransfer(ResourceTransferStartRequestV1 {
        operation_key: key(operation),
        transfer_id: ResourceTransferId::new(transfer).expect("transfer id"),
        allocation: leg.into(),
        expected_account_revision,
        destination: Some(account("dest")),
        at,
        completion_certificate: certificate.clone(),
    });
    fx.enqueue_command_ahead(
        CUSTODIAN,
        at,
        resource_command(&ResourceCommandV1 {
            subject: holder(CUSTODIAN),
            request,
        })
        .expect("resource command"),
        ahead,
    );
}

/// G-142 gap (a), on one path: one boundary whose later packets read what
/// its earlier packets settled under a completion lease (the packets of
/// tracked commands, which the boundary before it at the same instant
/// admitted). A transfer starts under its lease; a second transfer under
/// the same identity, of another leg, reads the first; a cancel closes a
/// demand, which moves its leg aside with its records; and a transfer of
/// that leg then reads the closed leg back. The custodian holds three
/// demands, each with a leg on the source account, and an empty account
/// `dest` at the same place.
fn lease_reads(path: SettlePath) -> (Trace, ResourceState) {
    with_path(path, || {
        let far = days(10 * 365);
        let mut state = root();
        for demand in [
            demand("custodian:1", CUSTODIAN, 4, far),
            demand("custodian:2", CUSTODIAN, 3, far),
        ] {
            state.install_demand(demand).expect("demand installs");
        }
        state
            .install_opening_account(ResourceAccount {
                id: account("dest"),
                revision: ResourceRevision::INITIAL,
                custodian: holder(CUSTODIAN),
                resource_revision: resource_revision(),
                unit_revision: unit(),
                balance: 0,
                capacity: None,
                protected_floor_policy: None,
                closed: false,
                place_scope: Some(ResourceScopeId::new("fixture:place:depot").expect("place")),
            })
            .expect("account installs");
        let mut fx = run_of(state);
        let mut trace = Trace::default();

        // Day 1: a pass of the custodian gives each of its demands a leg,
        // and a single-step lease of the transfer of the third is taken.
        fx.settle_at(days(1));
        let revision = fx.state().state_revision;
        pass(&mut fx, CUSTODIAN, "g142:lease:pass", revision, 3);
        trace.settle(&mut fx, days(1));
        let state = fx.state();
        let [first, cancelled, moved] =
            ["custodian:0", "custodian:1", "custodian:2"].map(|name| leg_of(&state, name));
        let account_revision = state.accounts[&moved.account].revision;
        let lease = lease_of(
            "g142-begin",
            key("g142:lease:begin"),
            &[
                CompletionLockedTargetV1::Account {
                    id: moved.account.clone(),
                    revision: account_revision,
                },
                CompletionLockedTargetV1::AllocationLeg {
                    id: moved.id.clone(),
                    revision: moved.revision,
                },
                CompletionLockedTargetV1::Demand {
                    id: moved.demand.clone(),
                    revision: moved.demand_revision,
                },
            ],
            fx.now(),
            Vec::new(),
            None,
            next_boundary(&fx.run),
        );
        let certificate = activate(&mut fx, "g142-begin", &lease);
        trace.note_state(&fx);

        // The commands of the boundary under test, which the next boundary
        // admits; their packets settle in the one after it. The later
        // transfers fail before their certificate is read, so they carry
        // the first one's.
        begin_transfer(
            &mut fx,
            &moved,
            "g142:lease:begin",
            "g142:transfer:t1",
            account_revision,
            &certificate,
            0,
        );
        begin_transfer(
            &mut fx,
            &first,
            "g142:lease:begin-again",
            "g142:transfer:t1",
            account_revision,
            &certificate,
            1,
        );
        cancel(
            &mut fx,
            CUSTODIAN,
            "custodian:1",
            "g142:lease:cancel-demand",
            2,
        );
        begin_transfer(
            &mut fx,
            &cancelled,
            "g142:lease:begin-cancelled",
            "g142:transfer:t2",
            account_revision,
            &certificate,
            3,
        );
        trace.settle_commands(&mut fx, days(1));
        let state = fx.state();
        (trace.finish(&fx), state)
    })
}

#[test]
fn a_later_packet_reads_what_an_earlier_packet_settled_under_a_lease() {
    let ((old, old_state), old_counts) = counted(|| lease_reads(SettlePath::Old));
    let ((new, new_state), new_counts) = counted(|| lease_reads(SettlePath::Fast));
    let ((named, named_state), named_counts) = counted(|| lease_reads(SettlePath::Named));
    assert_paths_ran(&old_counts, &new_counts);
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_same(&old, &new);
    assert_same(&old, &named);
    assert_eq!(old_state, new_state, "the same root on the fast path");
    assert_eq!(
        old_state, named_state,
        "the same root on the forced fallback"
    );
    // The scenario does what it claims: the first transfer started, the
    // cancel closed its demand, and neither later transfer applied.
    let transfer = |name: &str| ResourceTransferId::new(name).expect("transfer id");
    assert!(
        old_state
            .transfers
            .contains_key(&transfer("g142:transfer:t1"))
    );
    assert!(
        !old_state
            .transfers
            .contains_key(&transfer("g142:transfer:t2"))
    );
    assert_eq!(
        old_state.outcomes[&key("g142:lease:cancel-demand")].status,
        ResourceOperationStatus::Applied
    );
    // Each later transfer settled and was refused: a recorded rejection, or
    // a skip trace that names its key.
    for later in ["g142:lease:begin-again", "g142:lease:begin-cancelled"] {
        let rejected = old_state
            .outcomes
            .get(&key(later))
            .is_some_and(|outcome| outcome.status == ResourceOperationStatus::Rejected);
        let named = format!("\"{later}\"");
        let skipped = old.skips.iter().any(|skip| skip.contains(&named));
        assert!(
            rejected || skipped,
            "{later}: {:?} {:?}",
            old_state.outcomes.get(&key(later)),
            old.skips
        );
    }
}

/// G-142 gap (d), on one path: a save after boundary n (the host's
/// month-end save: its drops, a seal, a release, and a continuation
/// checkpoint), restored when `restore` holds, then boundary n+1, whose
/// later packets read records an earlier packet of the boundary settled and
/// records boundary n settled, and the boundary after it at the same
/// instant, in which the cancels n+1 admitted settle, the second reading the
/// demand the first cancelled. The unbroken run makes the same save at the
/// same point.
fn save_restore(restore: bool) -> Trace {
    let mut fx = run();
    let mut trace = Trace::default();
    fx.settle_at(days(1));
    let revision = fx.state().state_revision;
    let settled = pass(&mut fx, SECOND, "g142:save:a", revision, 3);
    pass(&mut fx, OUTSIDER, "g142:save:b", plus(revision, 9), 2);
    trace.settle(&mut fx, days(1));
    let save = fx.save();
    if restore {
        fx.run = save.restore(&fx.store).expect("the save restores");
        assert!(
            fx.run.plugin_host_diagnostics().is_empty(),
            "a restored run starts with no diagnostics"
        );
    }
    trace.note_state(&fx);

    fx.settle_at(days(2));
    let revision = fx.state().state_revision;
    let first = pass(&mut fx, SECOND, "g142:save:first", revision, 3);
    let at = fx.now();
    enqueue_resource_allocation(&mut fx.run, at, &holder(SECOND), &first)
        .expect("the resend enqueues");
    enqueue_resource_allocation(&mut fx.run, at, &holder(SECOND), &settled)
        .expect("the resend of boundary n's pass enqueues");
    pass(&mut fx, OUTSIDER, "g142:save:first", plus(revision, 1), 2);
    cancel(&mut fx, CUSTODIAN, "custodian:0", "g142:save:cancel:a", 0);
    cancel(&mut fx, CUSTODIAN, "custodian:0", "g142:save:cancel:b", 1);
    trace.settle_commands(&mut fx, days(2));
    trace.finish(&fx)
}

#[test]
fn a_save_and_restore_between_boundaries_settles_the_next_as_an_unbroken_run() {
    let (unbroken, unbroken_counts) = counted(|| save_restore(false));
    let (restored, restored_counts) = counted(|| save_restore(true));
    assert!(
        unbroken_counts.seals > 0 && restored_counts.seals > 0,
        "both runs move records aside: {unbroken_counts:?} {restored_counts:?}"
    );
    assert_never_fell_back(&unbroken, &restored);
    assert_same(&unbroken, &restored);
    // The cancels settled after the restore: the first applied, and the
    // second read the demand it cancelled.
    for (name, status) in [
        ("g142:save:cancel:a", ResourceOperationStatus::Applied),
        ("g142:save:cancel:b", ResourceOperationStatus::Rejected),
    ] {
        assert!(
            restored
                .statuses
                .iter()
                .any(|(key, settled)| key == name && *settled == status),
            "{name}: {:?}",
            restored.statuses
        );
    }
}

// G-144: the per-operation undo log.
//
// The fast path takes an operation back on its undo log; the copy it
// replaced stays on every other path. The tests below require: that each of
// the three take-back routes ran on the log for an applied operation (a
// rejection, a room shortage, the `LimitExceeded` take-back) and gave what
// the old path gives; that an operation taken back at any of its writes, or
// at either end point, leaves its root as it found it (the fault sweep); and
// that random runs settle byte-identically on the log and on the copy (the
// property test). Every take-back on the log also checks itself against a
// debug copy of the root, and every operation that settles checks that its
// log would have taken it back (`crate::undo`).

/// The room shortage scenario, on one path: rejected passes fill the hot
/// outcome budget in one boundary, and in the next an accepted pass finds no
/// room for its outcome. It applies, and its writes are taken back on the
/// room route.
fn room_after_rejections(path: SettlePath) -> Trace {
    with_path(path, || {
        let mut fx = run_of(root_under(tight_limits(Some(TIGHT_OUTCOMES), None)));
        let mut trace = Trace::default();
        fx.settle_at(days(1));
        let revision = fx.state().state_revision;
        for (index, requester) in [OUTSIDER, CUSTODIAN, SECOND, OUTSIDER, CUSTODIAN, SECOND]
            .into_iter()
            .enumerate()
        {
            pass(
                &mut fx,
                requester,
                &format!("g144:room:stale:{index}"),
                plus(revision, 100),
                2,
            );
        }
        trace.settle(&mut fx, days(1));
        trace.note_state(&fx);
        fx.settle_at(days(2));
        let revision = fx.state().state_revision;
        pass(&mut fx, SECOND, "g144:room:accepted", revision, 3);
        trace.settle(&mut fx, days(2));
        trace.finish(&fx)
    })
}

/// The byte cap scenario on applied passes, on one path: three passes that
/// each apply, the third of which the cap `cap` refuses (`RootLimit`). Its
/// writes are taken back on the limit route.
fn cap_after_applied(path: SettlePath, cap: usize) -> Trace {
    with_path(path, || {
        let mut fx = run_of(root_under(tight_limits(None, Some(cap))));
        let mut trace = Trace::default();
        fx.settle_at(days(1));
        queue_broken(&mut fx, BROKEN.len());
        trace.settle(&mut fx, days(1));
        trace.finish(&fx)
    })
}

#[test]
fn the_undo_log_takes_an_applied_operation_back_on_each_route_as_the_copy_does() {
    // The room route.
    let (old, old_counts) = counted(|| room_after_rejections(SettlePath::Old));
    let (new, new_counts) = counted(|| room_after_rejections(SettlePath::Fast));
    let (named, named_counts) = counted(|| room_after_rejections(SettlePath::Named));
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_eq!(log_rollbacks(&old_counts), 0, "{old_counts:?}");
    assert!(
        old.skips
            .iter()
            .any(|skip| skip.contains("g144:room:accepted")
                && (skip.contains("ArchiveBacklog") || skip.contains("ReservedCapacity"))),
        "the budget refuses the accepted pass: {:?}",
        old.skips
    );
    assert!(
        !old.statuses
            .iter()
            .any(|(key, _)| key == "g144:room:accepted"),
        "the refused pass leaves no outcome: {:?}",
        old.statuses
    );
    assert!(
        new_counts.log_rollbacks_room > 0 && new_counts.log_rollbacks_apply > 0,
        "the undo log took the rejections and the refused pass back: {new_counts:?}"
    );
    assert_same(&old, &new);
    assert_same(&old, &named);

    // The limit route.
    let cap = cap_between(broken_probe(2), broken_probe(3));
    let (old, old_counts) = counted(|| cap_after_applied(SettlePath::Old, cap));
    let (new, new_counts) = counted(|| cap_after_applied(SettlePath::Fast, cap));
    let (named, named_counts) = counted(|| cap_after_applied(SettlePath::Named, cap));
    assert_never_fell_back(&old, &new);
    assert_named_ran(&named_counts, &named);
    assert_eq!(log_rollbacks(&old_counts), 0, "{old_counts:?}");
    assert!(
        old.skips.iter().any(|skip| skip.contains("RootLimit")),
        "the cap {cap} refuses the third pass: {:?}",
        old.skips
    );
    assert!(
        new_counts.log_rollbacks_limit > 0,
        "the undo log took the applied pass the cap refused back: {new_counts:?}"
    );
    assert_same(&old, &new);
    assert_same(&old, &named);
}

#[test]
fn the_undo_log_restores_the_root_at_every_write_of_every_operation_of_the_runs() {
    use crate::undo::sweep;
    let before = sweep::checked();
    sweep::with_sweep(|| {
        scenario(SettlePath::Fast);
        same_boundary_reads(SettlePath::Fast);
        lease_reads(SettlePath::Fast);
        backlog_scenario(SettlePath::Fast);
        room_after_rejections(SettlePath::Fast);
        let cap = cap_between(broken_probe(2), broken_probe(3));
        cap_after_applied(SettlePath::Fast, cap);
    });
    assert_swept(before);
}

/// Requires that the sweeps since `before` took operations back at their
/// writes, and on the log at both forced end points: the room route and the
/// limit route each, a rejection's take-back not counted.
fn assert_swept(before: crate::undo::sweep::Checked) {
    let after = crate::undo::sweep::checked();
    assert!(
        after.trips > before.trips && after.room > before.room && after.limit > before.limit,
        "the sweep took operations back at their writes and at both end points: \
         {before:?} then {after:?}"
    );
}

/// A `CreateAccount` of the custodian's account `name`.
fn create_account(operation: &str, name: &str) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::CreateAccount(crate::ResourceCreateAccountRequestV1 {
        operation_key: key(operation),
        account: ResourceAccount {
            id: account(name),
            revision: ResourceRevision::INITIAL,
            custodian: holder(CUSTODIAN),
            resource_revision: resource_revision(),
            unit_revision: unit(),
            balance: 0,
            capacity: None,
            protected_floor_policy: None,
            closed: false,
            place_scope: Some(ResourceScopeId::new("fixture:place:depot").expect("place")),
        },
    })
}

/// A run budget revision of `state`'s budget that grows its total by
/// `grow` units and retires `retire`.
fn revise_budget(
    state: &ResourceState,
    operation: &str,
    grow: u64,
    retire: &[crate::CompletionPartitionKeyV1],
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::ReviseRunBudget(crate::ResourceReviseRunBudgetRequestV1 {
        operation_key: key(operation),
        expected_budget_revision: state.run_budget.revision,
        total_completion_units: state.run_budget.total_completion_units + grow,
        shared_pending_slots: state.run_budget.shared_pending_slots,
        retire: retire.iter().cloned().collect(),
        add: Vec::new(),
        evidence: fixture::evidence("g144:budget"),
    })
}

/// One operation of every kind the corpus below settles, on a whole root
/// on the fast path's checks, with the sweep on: each is taken back at each
/// of its writes and at both end points. Whether each applies or is refused
/// does not matter: both write, and both are swept.
#[test]
fn the_undo_log_restores_the_root_at_every_write_of_each_operation_kind() {
    use crate::undo::sweep;
    // A root with a completion lease, a transfer under way, a cancelled
    // demand, and hot terminal records attached.
    let (_, mut state) = lease_reads(SettlePath::Fast);
    state.settling.checks = crate::settle::OperationChecks::Limits;
    let before = sweep::checked();
    // After each step the root is whole and valid, and its running byte
    // count is the split copy's, whatever the operation's result.
    let check = |state: &mut ResourceState, step: &str| {
        state
            .validate()
            .unwrap_or_else(|error| panic!("the root is valid after {step}: {error}"));
        state.assert_running_root_bytes();
    };
    let settle = |state: &mut ResourceState, request: &ResourceOperationRequestV1| {
        // A refusal for room or a limit is an error here; the sweep has
        // already checked every take-back of the operation, and the root is
        // checked after it.
        let result = state.apply_operation(request);
        let step = format!(
            "{} ({:?})",
            request.operation_key().as_str(),
            result.as_ref().map(|outcome| outcome.status)
        );
        check(state, &step);
    };
    sweep::with_sweep(|| {
        let later = days(400);
        // Expiry ticks: leases, then external participants.
        settle(
            &mut state,
            &ResourceOperationRequestV1::Completion(crate::ResourceCompletionOperationV1::Expire(
                crate::ExpireCompletionCapacityV1 {
                    at: later,
                    current_boundary: 1_000,
                    candidate_limit: 8,
                },
            )),
        );
        settle(
            &mut state,
            &ResourceOperationRequestV1::Completion(
                crate::ResourceCompletionOperationV1::ExpireExternalParticipants(
                    crate::ExpireExternalCompletionParticipantGrantsV1 {
                        at: later,
                        current_boundary: 1_000,
                        candidate_limit: 8,
                    },
                ),
            ),
        );
        // Accounts: a new one, and another under an account id taken.
        settle(&mut state, &create_account("g144:account:new", "g144:new"));
        settle(
            &mut state,
            &create_account("g144:account:again", "g144:new"),
        );
        // Demands: submitted, amended, allocated, and cancelled.
        let submitted = demand("g144:submitted", SECOND, 9, days(500));
        settle(
            &mut state,
            &ResourceOperationRequestV1::SubmitDemand(crate::ResourceSubmitDemandRequestV1 {
                operation_key: key("g144:demand:submit"),
                demand: submitted.clone(),
            }),
        );
        if let Some(current) = state.demands.get(&submitted.id).cloned() {
            let mut replacement = current.clone();
            replacement.requested += 1;
            settle(
                &mut state,
                &ResourceOperationRequestV1::AmendDemand(crate::ResourceAmendDemandRequestV1 {
                    operation_key: key("g144:demand:amend"),
                    expected_demand_revision: current.revision,
                    replacement,
                }),
            );
        }
        for (name, ahead) in [("g144:allocate:fresh", 0), ("g144:allocate:stale", 100)] {
            let request = ResourceAllocationRequestV1 {
                operation_key: key(name),
                expected_state_revision: plus(state.state_revision, ahead),
                at: later,
                candidate_limit: 3,
            };
            let result = state.settle_authorized_allocation(&holder(SECOND), &request, later);
            check(&mut state, &format!("{name} ({:?})", result.map(|_| ())));
        }
        if let Some(open) = state.demands.get(&demand_id("second:0")).cloned() {
            settle(
                &mut state,
                &ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
                    operation_key: key("g144:demand:cancel"),
                    demand: open.id.clone(),
                    expected_demand_revision: open.revision,
                }),
            );
        }
        // Run budget revisions: the totals, then a retired partition with
        // its admission epoch.
        let grow = revise_budget(&state, "g144:budget:grow", 1, &[]);
        settle(&mut state, &grow);
        let retire = state
            .run_budget
            .partitions
            .iter()
            .map(crate::CompletionCapacityPartitionV1::key)
            .take(1)
            .collect::<Vec<_>>();
        let retire = revise_budget(&state, "g144:budget:retire", 0, &retire);
        settle(&mut state, &retire);
    });
    assert_swept(before);
}

/// The fixed generator of the property test: `SplitMix64`, the algorithm of
/// `canwu_core::DeterministicRng`, which this crate cannot name without a
/// new dependency.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// A value in `0..upper`.
    fn below(&mut self, upper: u64) -> u64 {
        self.next() % upper
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[usize::try_from(self.below(values.len() as u64)).expect("index")]
    }
}

/// The requesters of the property test's runs.
const REQUESTERS: [u64; 3] = [SECOND, OUTSIDER, CUSTODIAN];

/// Mixed into a run's seed for its rejection bursts' own stream
/// ([`random_run`]), so that its other draws keep their sequence.
const ROOM_BURST_STREAM: u64 = 0x0144_0144_0144_0144;

/// One random run of `boundaries` boundaries from `seed`, on the fast path,
/// its operations taken back on a whole-root copy when `copy` holds and on
/// the undo log otherwise. Returns the run's trace and the sequence it
/// settled, for a failure message. The same seed draws the same sequence on
/// both.
#[allow(clippy::too_many_lines)]
fn random_run(seed: u64, boundaries: i64, copy: bool, growth: usize) -> (Trace, Vec<String>) {
    crate::settle::switch::with_copy_rollback(copy, || {
        with_path(SettlePath::Fast, || {
            let mut rng = SplitMix(seed);
            let mut sequence = Vec::new();
            // The root: the fixture's demands, a few more with random
            // expiries, a hot outcome budget that some seeds keep tight, and
            // a byte cap that some seeds set: the root's size with its extra
            // demands, and room for up to two passes' `growth` more.
            let outcomes = rng.pick(&[None, Some(4), Some(6), Some(10)]);
            let mut extra = Vec::new();
            let mut names = vec![
                ("second:0", SECOND),
                ("second:1", SECOND),
                ("second:2", SECOND),
                ("outsider:0", OUTSIDER),
                ("outsider:1", OUTSIDER),
                ("custodian:0", CUSTODIAN),
            ]
            .into_iter()
            .map(|(name, requester)| (name.to_owned(), requester))
            .collect::<Vec<_>>();
            for index in 0..rng.below(4) {
                let requester = rng.pick(&REQUESTERS);
                let name = format!("random:{index}");
                let expires = days(i64::try_from(rng.below(6)).expect("days") + 2);
                let quantity = rng.below(6) + 1;
                extra.push(demand(&name, requester, quantity, expires));
                sequence.push(format!(
                    "demand {name} of {requester} for {quantity} until {expires:?}"
                ));
                names.push((name, requester));
            }
            let with_extra = |cap: Option<usize>| {
                let mut state = root_under(tight_limits(outcomes, cap));
                for demand in &extra {
                    state
                        .install_demand(demand.clone())
                        .expect("demand installs");
                }
                state
            };
            // The rejection bursts' own stream (see below); drawn from
            // only in runs with a tight hot outcome budget.
            let mut bursts = SplitMix(seed ^ ROOM_BURST_STREAM);
            let cap = if rng.below(2) == 0 {
                None
            } else {
                let size = with_extra(None)
                    .encoded_root_bytes_by_copy()
                    .expect("the root's size is measured");
                let margin = rng.below(2 * growth as u64 + 1);
                // A run with a tight budget as well draws more room under
                // the cap from the bursts' stream (CM Design's ruling (b),
                // 2026-12-19): with at most two passes' growth, the cap
                // refuses a burst's rejections before they fill the
                // budget, so the run could take the limit route only.
                let more = outcomes.map_or(0, |budget| {
                    bursts.below((budget as u64 + 2) * growth as u64 + 1)
                });
                Some(cap_for(
                    size + usize::try_from(margin + more).expect("margin"),
                ))
            };
            sequence.push(format!("hot outcome budget {outcomes:?}, byte cap {cap:?}"));
            let mut fx = run_of(with_extra(cap));
            let mut trace = Trace::default();
            let mut sent: Vec<(u64, ResourceAllocationRequestV1)> = Vec::new();
            let mut keys = 0_u64;
            // CM Design's ruling (b), 2026-12-19: a room take-back beside a
            // limit take-back in one run. In a run with a tight hot outcome
            // budget, some boundaries end with a burst of stale passes that
            // fills the budget, and the next boundary opens with a pass at
            // its revision, which then finds no room for its outcome (as
            // `room_after_rejections` does). A run with a byte cap as well
            // can take both routes. The bursts draw from a stream of their
            // own (the seed xor `ROOM_BURST_STREAM`), so the run's other
            // draws keep their sequence; a run without a tight budget draws
            // nothing from it and settles as before.
            let mut after_burst = false;
            for day in 1..=boundaries {
                let at = days(day);
                fx.settle_at(at);
                let revision = fx.state().state_revision;
                let mut ahead = 0_u64;
                let mut commands = 0_u64;
                let mut archive = None;
                if after_burst {
                    after_burst = false;
                    let requester = bursts.pick(&REQUESTERS);
                    let name = format!("g144:burst:{day}:accepted");
                    pass(&mut fx, requester, &name, plus(revision, ahead), 3);
                    sequence.push(format!(
                        "day {day}: pass {name} of {requester} after a burst"
                    ));
                    ahead += 1;
                }
                for _ in 0..=rng.below(5) {
                    match rng.below(7) {
                        // A pass at the revision it should settle at.
                        0 | 1 => {
                            let requester = rng.pick(&REQUESTERS);
                            keys += 1;
                            let name = format!("g144:random:{keys}");
                            let request = pass(&mut fx, requester, &name, plus(revision, ahead), 3);
                            sequence.push(format!("day {day}: pass {name} of {requester}"));
                            sent.push((requester, request));
                            ahead += 1;
                        }
                        // A stale pass, rejected.
                        2 => {
                            let requester = rng.pick(&REQUESTERS);
                            keys += 1;
                            let name = format!("g144:random:{keys}");
                            pass(&mut fx, requester, &name, plus(revision, 100), 2);
                            sequence.push(format!("day {day}: stale pass {name} of {requester}"));
                            ahead += 1;
                        }
                        // A resend of a request sent earlier.
                        3 if !sent.is_empty() => {
                            let index =
                                usize::try_from(rng.below(sent.len() as u64)).expect("index");
                            let (requester, request) = sent[index].clone();
                            enqueue_resource_allocation(
                                &mut fx.run,
                                at,
                                &holder(requester),
                                &request,
                            )
                            .expect("the resend enqueues");
                            sequence.push(format!(
                                "day {day}: resend {}",
                                request.operation_key.as_str()
                            ));
                        }
                        // Another request under a key taken earlier.
                        4 if !sent.is_empty() => {
                            let index =
                                usize::try_from(rng.below(sent.len() as u64)).expect("index");
                            let name = sent[index].1.operation_key.as_str().to_owned();
                            let requester = rng.pick(&REQUESTERS);
                            pass(&mut fx, requester, &name, plus(revision, ahead + 1), 1);
                            sequence.push(format!("day {day}: taken key {name} by {requester}"));
                        }
                        // A cancel of a demand by its requester.
                        5 => {
                            let index =
                                usize::try_from(rng.below(names.len() as u64)).expect("index");
                            let (name, requester) = names[index].clone();
                            keys += 1;
                            let operation = format!("g144:cancel:{keys}");
                            cancel_at(&mut fx, at, requester, &name, &operation, commands);
                            sequence.push(format!("day {day}: cancel {name} as {operation}"));
                            commands += 1;
                        }
                        // An archive commit, queued first.
                        _ => {
                            if archive.is_none() {
                                let hot = fx.state();
                                let limit = hot
                                    .terminal_archive_candidates
                                    .len()
                                    .min(fx.candidate_limit);
                                if limit > 0 {
                                    let prepared = hot
                                        .prepare_resource_archive(limit, &fx.store)
                                        .expect("prepare a commit");
                                    archive = Some(
                                        enqueue_resource_archive(&mut fx.run, &prepared, &fx.store)
                                            .expect("the commit enqueues"),
                                    );
                                    sequence.push(format!("day {day}: archive {limit}"));
                                }
                            }
                        }
                    }
                }
                // The burst, after the boundary's other packets, so their
                // revisions stay as drawn.
                if let Some(budget) = outcomes
                    && bursts.below(3) == 0
                {
                    // As many as the budget has free, and one more, so that
                    // a capped run spends as few bytes on it as it can.
                    let free = budget.saturating_sub(fx.state().hot_operation_outcomes());
                    for index in 0..=free {
                        let requester = bursts.pick(&REQUESTERS);
                        let name = format!("g144:burst:{day}:{index}");
                        pass(&mut fx, requester, &name, plus(revision, 100), 2);
                    }
                    sequence.push(format!("day {day}: a burst of {} stale passes", free + 1));
                    after_burst = true;
                }
                if commands > 0 {
                    trace.settle_commands(&mut fx, at);
                } else {
                    trace.settle(&mut fx, at);
                }
                if let Some(receipt) = archive {
                    finalize_resource_archive_retention(&mut fx.run, &fx.store, &receipt)
                        .expect("the retention finalizes");
                    trace.settle(&mut fx, at);
                    fx.commit_all();
                }
                trace.note_state(&fx);
            }
            (trace.finish(&fx), sequence)
        })
    })
}

/// Settles each seed's random run on the undo log and on the copy, and
/// requires the two byte-identical: boundary receipts and head hashes, root
/// encodings and state hashes, outcomes, skips, and events.
fn assert_runs_match(seeds: impl IntoIterator<Item = u64>, boundaries: i64) {
    // One applied pass's growth of the root, which the byte caps are drawn
    // from.
    let growth = broken_probe(3) - broken_probe(2);
    let mut log_counts = Counts::default();
    let mut copy_counts = Counts::default();
    let mut per_seed = Vec::new();
    let mut mixed = false;
    for seed in seeds {
        let ((logged, sequence), log) = counted(|| random_run(seed, boundaries, false, growth));
        let ((copied, _), copy) = counted(|| random_run(seed, boundaries, true, growth));
        let context = format!("seed {seed}, sequence {sequence:#?}");
        assert_never_fell_back(&logged, &copied);
        assert_eq!(
            logged.boundaries, copied.boundaries,
            "receipts and head hashes: {context}"
        );
        assert_eq!(logged.statuses, copied.statuses, "outcomes: {context}");
        assert_eq!(logged.skips, copied.skips, "skips: {context}");
        assert_eq!(
            logged.states, copied.states,
            "root encodings and state hashes: {context}"
        );
        assert_eq!(logged.events, copied.events, "events: {context}");
        assert_eq!(
            log.copy_rollbacks, 0,
            "the logged run copies nothing: {context}"
        );
        assert_eq!(
            log_rollbacks(&copy),
            0,
            "the copied run logs nothing: {context}"
        );
        log_counts.log_rollbacks_apply += log.log_rollbacks_apply;
        log_counts.log_rollbacks_room += log.log_rollbacks_room;
        log_counts.log_rollbacks_limit += log.log_rollbacks_limit;
        copy_counts.copy_rollbacks += copy.copy_rollbacks;
        mixed |= log.log_rollbacks_apply > 0
            && log.log_rollbacks_room > 0
            && log.log_rollbacks_limit > 0
            && copy.copy_rollbacks > 0;
        per_seed.push(format!(
            "seed {seed}: apply {}, room {}, limit {}, copy {}",
            log.log_rollbacks_apply,
            log.log_rollbacks_room,
            log.log_rollbacks_limit,
            copy.copy_rollbacks
        ));
    }
    // Every route of the undo log is taken across the seeds.
    assert!(
        log_counts.log_rollbacks_apply > 0
            && log_counts.log_rollbacks_room > 0
            && log_counts.log_rollbacks_limit > 0
            && copy_counts.copy_rollbacks > 0,
        "every route took operations back across the seeds: {per_seed:#?}"
    );
    // CM Design's ruling (b), 2026-12-19: the room route and the limit route
    // share one undo log in some run, which applies and copies as well.
    assert!(
        mixed,
        "some run took room and limit take-backs together, with apply and copy: {per_seed:#?}"
    );
}

/// Eight fixed seeds of six boundaries, up to five packets each; expected to
/// take under a minute in a debug build.
#[test]
fn random_runs_settle_the_same_on_the_undo_log_as_on_the_copy() {
    // 7_144 reaches the room route within 6 boundaries; see the _long
    // variant. 44_144 takes room and limit in one run within 6
    // boundaries; see the _long variant.
    assert_runs_match([144, 1_144, 2_144, 3_144, 4_144, 5_144, 7_144, 44_144], 6);
}

/// The longer variant: 32 seeds of twelve boundaries.
#[test]
#[ignore = "long: run by hand"]
fn random_runs_settle_the_same_on_the_undo_log_as_on_the_copy_long() {
    assert_runs_match((0..32).map(|seed| 144_000 + seed), 12);
}

#[test]
fn a_clone_or_decoded_root_has_no_undo_log() {
    let mut state = root();
    state.settling.checks = crate::settle::OperationChecks::Limits;
    state.begin_operation_log();
    assert!(state.undo.is_active());
    let clone = state.clone();
    assert!(!clone.undo.is_active(), "a clone starts with no log");
    let decoded: ResourceState =
        serde_json::from_slice(&serde_json::to_vec(&state).expect("encodes")).expect("decodes");
    assert!(!decoded.undo.is_active(), "a decoded root has no log");
    assert_eq!(
        serde_json::to_vec(&clone).expect("encodes"),
        serde_json::to_vec(&state).expect("encodes"),
        "the log is never encoded"
    );
    assert_eq!(clone, state, "the log is never compared");
    state.end_operation_log();
    assert!(!state.undo.is_active());
}

/// Roots that hold what a count could miss: the leased root (hot terminal
/// records, a lease and its admission epoch, a transfer, live records
/// attached), an empty root, a root with an archive horizon, a root with
/// records waiting for archive room and settled batch members, and one whose
/// run budget holds two partitions under one epoch key (the first takes the
/// epoch, as split takes it).
fn counted_roots() -> Vec<(&'static str, ResourceState)> {
    let (_, leased) = lease_reads(SettlePath::Old);
    let empty = ResourceState::empty(limits(None)).expect("an empty root");
    let mut horizon = root();
    horizon.archive_horizon = Some(crate::ResourceArchiveHorizonStateV1 {
        dated_from: days(1),
        line: None,
        cut: None,
        advance: None,
        filter_root: None,
        filter_count: 0,
        first_limited_revision: 1,
        prune: None,
    });
    let mut waiting = leased.clone();
    waiting.terminal_archive_waiting.insert(
        u64::MAX,
        crate::ResourceTerminalRecordKeyV1::Outcome(key("g144:waiting")),
    );
    waiting.completion_leases.batch_members.insert(
        crate::CompletionLeaseAcquisitionId::new("g144:lease:batch").expect("acquisition"),
        [(
            key("g144:member"),
            crate::CompletionBatchMemberStateV1::Settled,
        )]
        .into_iter()
        .collect(),
    );
    let mut doubled = leased.clone();
    let epoch_keys = doubled
        .completion_leases
        .epochs
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let partition = doubled
        .run_budget
        .partitions
        .iter()
        .find(|partition| {
            epoch_keys.contains(&(
                partition.authority.clone(),
                partition.operation_namespace.clone(),
            ))
        })
        .or_else(|| doubled.run_budget.partitions.first())
        .cloned()
        .expect("the leased root holds a partition");
    let at = doubled
        .run_budget
        .partitions
        .iter()
        .position(|held| held.key() == partition.key())
        .expect("the partition is held");
    doubled.run_budget.partitions.insert(at + 1, partition);
    vec![
        ("leased", leased),
        ("empty", empty),
        ("horizon", horizon),
        ("waiting and batch members", waiting),
        ("two partitions under one epoch key", doubled),
    ]
}

#[test]
fn the_counted_root_size_is_the_split_copys() {
    for (name, mut state) in counted_roots() {
        let reference = state.encoded_root_bytes_by_copy();
        for checks in [
            crate::settle::OperationChecks::Full,
            crate::settle::OperationChecks::Limits,
        ] {
            state.settling.checks = checks;
            assert_eq!(
                state.encoded_root_bytes_counted(),
                reference,
                "{name}, {checks:?}"
            );
            assert_eq!(state.encoded_root_bytes(), reference, "{name}, {checks:?}");
        }
        // The running count, from the whole root.
        assert_eq!(state.running_root_bytes(), reference, "{name}, running");
    }
}

// ---------------------------------------------------------------------------
// G-144, stage 2: the running byte count
// ---------------------------------------------------------------------------
//
// The fast path's limit check reads a running count of the root's persisted
// bytes (`crate::running_bytes`). Debug builds compare it with the split
// copy's after every operation, and every build once per boundary, so every
// suite above checks it on every operation of the fast path. The tests below
// pin the traps the brief names, one each, on a whole root written through
// the log's methods as the operations write it, and check that the count is
// never counted from the whole root again on the way.

/// Requires the running count of `state` to equal the split copy's, after
/// `step`.
fn assert_count(state: &mut ResourceState, step: &str) -> usize {
    let running = state
        .running_root_bytes()
        .unwrap_or_else(|error| panic!("the running count counts after {step}: {error}"));
    let reference = state
        .encoded_root_bytes_by_copy()
        .unwrap_or_else(|error| panic!("the split copy counts after {step}: {error}"));
    assert_eq!(running, reference, "the running count after {step}");
    running
}

/// Runs `steps` on a running count of `state`, and requires it to have been
/// counted from the whole root only once: every step was followed key by
/// key.
fn followed(mut state: ResourceState, steps: impl FnOnce(&mut ResourceState)) {
    let ((), counts) = counted(|| {
        assert_count(&mut state, "the first count");
        steps(&mut state);
    });
    assert_eq!(
        counts.running_counts_from_whole, 1,
        "the count followed every step: {counts:?}"
    );
}

#[test]
fn the_running_count_follows_fields_and_entries_that_appear_and_go() {
    followed(root(), |state| {
        // A field skipped while empty: its first entry adds its name, its
        // braces and a comma; its last entry takes them away again.
        let outcome = |name: &str| crate::ResourceTerminalRecordKeyV1::Outcome(key(name));
        state.undo.terminal_archive_waiting.insert(
            &mut state.terminal_archive_waiting,
            7,
            outcome("g144:waiting:7"),
        );
        assert_count(state, "the first waiting record");
        state.undo.terminal_archive_waiting.insert(
            &mut state.terminal_archive_waiting,
            8,
            outcome("g144:waiting:8"),
        );
        assert_count(state, "the second waiting record");
        for sequence in [7, 8] {
            state
                .undo
                .terminal_archive_waiting
                .remove(&mut state.terminal_archive_waiting, &sequence);
            assert_count(state, &format!("waiting record {sequence} leaving"));
        }
        // A set that empties and fills again.
        let dirty = state.dirty_demands.iter().cloned().collect::<Vec<_>>();
        for id in &dirty {
            state
                .undo
                .dirty_demands
                .remove(&mut state.dirty_demands, id);
            assert_count(state, &format!("dirty demand {} leaving", id.as_str()));
        }
        for id in dirty.iter().take(2) {
            state
                .undo
                .dirty_demands
                .insert(&mut state.dirty_demands, id.clone());
            assert_count(state, &format!("dirty demand {} back", id.as_str()));
        }
        // An index instant: its first member, a second, both leaving (the
        // instant stays, empty), and the instant leaving.
        let at = days(77);
        for name in ["second:0", "second:1"] {
            state
                .undo
                .demand_due_index
                .insert(&mut state.demand_due_index, at, demand_id(name));
            assert_count(state, &format!("{name} due at day 77"));
        }
        for name in ["second:0", "second:1"] {
            state
                .undo
                .demand_due_index
                .remove(&mut state.demand_due_index, &at, &demand_id(name));
            assert_count(state, &format!("{name} no longer due at day 77"));
        }
        state
            .undo
            .demand_due_index
            .retain_nonempty(&mut state.demand_due_index);
        assert_count(state, "the empty instant leaving");
        // The whole expiry index, instant by instant.
        let instants = state
            .demand_expiry_index
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for at in instants {
            state
                .undo
                .demand_expiry_index
                .remove_key(&mut state.demand_expiry_index, &at);
            assert_count(state, &format!("expiry instant {at:?} leaving"));
        }
        // A whole-tier field skipped while `None`.
        let horizon = state.archive_horizon.take();
        assert_count(state, "the horizon leaving");
        state.archive_horizon = horizon.or(Some(crate::ResourceArchiveHorizonStateV1 {
            dated_from: days(1),
            line: None,
            cut: None,
            advance: None,
            filter_root: None,
            filter_count: 0,
            first_limited_revision: 1,
            prune: None,
        }));
        assert_count(state, "the horizon back");
        // A record map's last entry leaving: every demand.
        let demands = state.demands.keys().cloned().collect::<Vec<_>>();
        for id in &demands {
            state.undo.demands.remove(&mut state.demands, id);
            assert_count(state, &format!("demand {} leaving", id.as_str()));
        }
    });
}

#[test]
fn the_running_count_counts_custom_encodings_and_keys_that_are_not_strings() {
    use crate::ResourceTerminalRecordKeyV1 as Key;
    followed(root(), |state| {
        // `holder_counts`: the hot ledger's requester counts, an entry list
        // in holder order, through the demands made archive candidates.
        // Each candidate is a `u64` key, the largest included; a candidate
        // demand also leaves the head with its reservation index entry.
        for (sequence, name) in [
            (u64::MAX - 1, "second:0"),
            (9, "second:1"),
            (10, "outsider:0"),
            (u64::MAX, "custodian:0"),
        ] {
            state
                .add_hot_candidate(sequence, Key::Demand(demand_id(name)))
                .expect("the demand becomes a candidate");
            assert_count(
                state,
                &format!("demand {name} a candidate under {sequence}"),
            );
        }
        for (sequence, name) in [(9, "second:1"), (u64::MAX, "custodian:0")] {
            let key = Key::Demand(demand_id(name));
            state
                .drop_hot_candidate(&key)
                .expect("the candidate leaves the ledger");
            state
                .undo
                .terminal_archive_candidates
                .remove(&mut state.terminal_archive_candidates, &sequence);
            assert_count(state, &format!("demand {name} no longer a candidate"));
        }
        // `custodian_account_sets`: a custodian index entry, grown, and a
        // new custodian's.
        for (custodian, name) in [
            (CUSTODIAN, "g144:custodied:a"),
            (CUSTODIAN, "g144:custodied:b"),
            (OUTSIDER, "g144:custodied:c"),
        ] {
            state
                .undo
                .custodian_accounts
                .entry_or_default(&mut state.custodian_accounts, holder(custodian))
                .insert(account(name));
            assert_count(state, &format!("account {name} in {custodian}'s index"));
        }
        state
            .undo
            .custodian_accounts
            .remove(&mut state.custodian_accounts, &holder(OUTSIDER));
        assert_count(state, "the outsider's index leaving");
        // `SimTime` keys: instants before and after the epoch's day.
        for (at, name) in [(days(0), "second:2"), (days(3_650), "outsider:1")] {
            state.undo.demand_expiry_index.insert(
                &mut state.demand_expiry_index,
                at,
                demand_id(name),
            );
            assert_count(state, &format!("{name} expiring at {at:?}"));
        }
    });
}

#[test]
fn the_running_count_counts_the_ledgers_numbers_at_their_width() {
    use crate::ResourceTerminalRecordKeyV1 as Key;
    followed(root(), |state| {
        // The hot ledger's bytes cross a power of ten when a candidate's
        // entry is counted in, and its record count goes from 9 to 10.
        state.hot_terminal.bytes = 99_990;
        state.hot_terminal.records = 8;
        assert_count(state, "the hot ledger's bytes and records set");
        for (sequence, name) in [(1, "second:0"), (2, "second:1")] {
            state
                .add_hot_candidate(sequence, Key::Demand(demand_id(name)))
                .expect("the demand becomes a candidate");
            let step = format!(
                "candidate {sequence}: {} records",
                state.hot_terminal.records
            );
            assert_count(state, &step);
        }
        // The live ledger's bytes cross a power of ten when an account's
        // entry is counted in.
        state.live.bytes = 9_999_990;
        assert_count(state, "the live ledger's bytes set");
        let mut opened = state
            .accounts
            .values()
            .next()
            .cloned()
            .expect("the root holds an account");
        opened.id = account("g144:width");
        state
            .undo
            .accounts
            .insert(&mut state.accounts, opened.id.clone(), opened);
        assert_count(state, "an account counted in");
        // A whole-tier counter from 99 to 100.
        state.next_admitted_sequence = 99;
        assert_count(state, "the sequence at 99");
        state.next_admitted_sequence = 100;
        assert_count(state, "the sequence at 100");
    });
}

#[test]
fn the_running_count_encodes_a_whole_field_again_when_it_changes() {
    let (_, leased) = lease_reads(SettlePath::Old);
    followed(leased, |state| {
        let grants = state.report_grants.keys().cloned().collect::<Vec<_>>();
        state.report_dirty_grants.extend(grants);
        assert_count(state, "the report grants dirtied");
        state.run_budget.total_completion_units += 1_000_000;
        assert_count(state, "the run budget's total");
        state.completion_leases.next_sequence += 1_000;
        assert_count(state, "the lease book's sequence");
        state.completion_leases.batch_members.insert(
            crate::CompletionLeaseAcquisitionId::new("g144:lease:batch").expect("acquisition"),
            [(
                key("g144:member"),
                crate::CompletionBatchMemberStateV1::Released,
            )]
            .into_iter()
            .collect(),
        );
        assert_count(state, "a batch member settled");
        state.completion_leases.batch_members.clear();
        assert_count(state, "the batch members gone");
        if let Some(definition) = state.definitions.values_mut().next() {
            definition.semantic_digest = "f".repeat(64);
        }
        assert_count(state, "a definition revised");
        if let Some(unit) = state.units.values_mut().next() {
            unit.symbol.push_str("-g144");
        }
        assert_count(state, "a unit revised");
        if let Some(partition) = state.run_budget.partitions.first_mut() {
            partition.guaranteed_units += 7;
        }
        assert_count(state, "a partition revised");
        state.conservation = crate::ConservationTotalsV1::default();
        assert_count(state, "the conservation totals");
    });
}

#[test]
fn the_running_count_follows_whole_fields_through_operations_and_between_them() {
    use crate::undo::{Rollback, Route};
    // Item 1: the whole fields are compared with the operation's start copy
    // during it, and with the last operation's copy between operations.
    let (_, leased) = lease_reads(SettlePath::Old);
    let mut state = leased;
    state.settling.checks = crate::settle::OperationChecks::Limits;
    let ((), counts) = counted(|| {
        assert_count(&mut state, "the first count");
        // Written in an operation, counted in it and after it.
        state.begin_operation_log();
        state.next_admitted_sequence += 1_000;
        state.run_budget.total_completion_units += 7;
        assert_count(&mut state, "whole fields written in an operation");
        state.conservation = crate::ConservationTotalsV1::default();
        assert_count(&mut state, "another whole field written in it");
        state.end_operation_log();
        assert_count(&mut state, "after the operation");
        // Written between operations, then an operation that writes none.
        state.completion_leases.next_sequence += 3;
        assert_count(&mut state, "a whole field written between operations");
        state.report_dirty_grants.clear();
        state.begin_operation_log();
        assert_count(&mut state, "an operation that found a field changed");
        state.end_operation_log();
        assert_count(&mut state, "after it");
        // Written, counted, and written back within one operation.
        state.begin_operation_log();
        let before = state.next_admitted_sequence;
        state.next_admitted_sequence = before + 90_000;
        assert_count(&mut state, "a field written");
        state.next_admitted_sequence = before;
        assert_count(&mut state, "the field written back");
        state.end_operation_log();
        assert_count(&mut state, "after the written-back field");
        // Written, counted, and taken back on the log.
        state.begin_operation_log();
        state.next_admitted_sequence += 1;
        state.run_budget.total_completion_units += 1;
        assert_count(&mut state, "fields an operation will lose");
        state.take_back_operation(Rollback::Log, Route::Limit);
        assert_count(&mut state, "the take-back on the log");
        state.end_operation_log();
        state.begin_operation_log();
        assert_count(&mut state, "the next operation's start");
        state.end_operation_log();
        // Taken back by a copy, held as the fast path holds one (G-145).
        state.undo.hold_copy();
        let copy = state.clone();
        state.next_admitted_sequence += 5;
        state.completion_leases.next_sequence += 5;
        assert_count(&mut state, "fields written before a copy take-back");
        state.take_back_operation(Rollback::Copy(Box::new(copy)), Route::Room);
        state.undo.release_copy();
        assert_count(&mut state, "the copy take-back");
        state.begin_operation_log();
        state.next_admitted_sequence += 2;
        assert_count(&mut state, "an operation after the copy take-back");
        state.end_operation_log();
        assert_count(&mut state, "the end");
    });
    assert_eq!(
        counts.running_counts_from_whole, 1,
        "the count followed every step: {counts:?}"
    );
}

#[test]
fn a_take_back_restores_the_running_count_with_the_root() {
    use crate::undo::{Rollback, Route};
    let mut state = root();
    state.settling.checks = crate::settle::OperationChecks::Limits;
    let ((), counts) = counted(|| {
        let start = assert_count(&mut state, "the first count");
        // On the log: key-level writes and whole-field writes, then the
        // take-back.
        state.begin_operation_log();
        let id = demand_id("second:0");
        state.undo.demands.remove(&mut state.demands, &id);
        state
            .undo
            .dirty_demands
            .insert(&mut state.dirty_demands, id);
        state.undo.demand_due_index.insert(
            &mut state.demand_due_index,
            days(5),
            demand_id("second:1"),
        );
        state.next_admitted_sequence += 1_000;
        assert_ne!(
            assert_count(&mut state, "the operation's writes"),
            start,
            "the writes change the count"
        );
        state.take_back_operation(Rollback::Log, Route::Limit);
        state.end_operation_log();
        assert_eq!(
            assert_count(&mut state, "the take-back on the log"),
            start,
            "the take-back restores the count"
        );
        // By a copy, held as the fast path holds one (G-145), the count kept.
        state.undo.hold_copy();
        let before = state.clone();
        let id = demand_id("second:2");
        state.undo.demands.remove(&mut state.demands, &id);
        state
            .undo
            .dirty_demands
            .insert(&mut state.dirty_demands, id);
        assert_ne!(
            assert_count(&mut state, "the copied operation's writes"),
            start
        );
        state.take_back_operation(Rollback::Copy(Box::new(before)), Route::Room);
        state.undo.release_copy();
        assert_eq!(
            assert_count(&mut state, "the take-back by a copy"),
            start,
            "the copy restores the count"
        );
    });
    assert_eq!(
        counts.running_counts_from_whole, 1,
        "both take-backs kept the count: {counts:?}"
    );
}

/// Review r1, S1: a take-back on the log of the boundary's first operation
/// to reach a limit check, whose count that check counts first from the
/// whole root, after the operation noted a requester's hot terminal
/// demands. Before the fix the requester was logged only while a count
/// was kept, so the take-back left the count too high.
#[test]
fn a_take_back_on_the_log_restores_a_count_first_built_inside_the_operation() {
    use crate::ResourceTerminalRecordKeyV1 as Key;
    use crate::undo::{Rollback, Route};
    let mut state = root();
    state.settling.checks = crate::settle::OperationChecks::Limits;
    // No count yet: the operation notes `[SECOND, 1]` in the hot ledger.
    state.begin_operation_log();
    state
        .add_hot_candidate(1, Key::Demand(demand_id("second:0")))
        .expect("the demand becomes a candidate");
    // The limit check's first count, from the whole root.
    state.running_root_bytes().expect("the limit check counts");
    state.take_back_operation(Rollback::Log, Route::Limit);
    state.end_operation_log();
    assert!(state.undo.running.is_some(), "the count is kept");
    assert_count(
        &mut state,
        "the take-back of the boundary's first counted operation",
    );
}

/// CM Design, fix round 1, case (a) of the stale-count bug G-145's build
/// found in stage 2: a take-back on the log after the operation's limit
/// check counted its writes. Before the fix the take-back did not note the
/// keys it wrote back, so the count kept the operation's writes.
#[test]
fn the_stale_count_bug_a_take_back_on_the_log_after_the_limit_checks_count() {
    use crate::undo::{Rollback, Route};
    let mut state = root();
    state.settling.checks = crate::settle::OperationChecks::Limits;
    let start = assert_count(&mut state, "the boundary's count");
    state.begin_operation_log();
    let id = demand_id("second:0");
    state.undo.demands.remove(&mut state.demands, &id);
    state
        .undo
        .dirty_demands
        .insert(&mut state.dirty_demands, id);
    state.next_admitted_sequence += 1_000;
    let checked = state.running_root_bytes().expect("the limit check counts");
    assert_ne!(checked, start, "the limit check counts the writes");
    state.take_back_operation(Rollback::Log, Route::Limit);
    state.end_operation_log();
    assert_eq!(
        assert_count(&mut state, "the take-back after the limit check"),
        start,
        "the take-back restores the count"
    );
}

/// CM Design, fix round 1, case (b) of the stale-count bug: a whole-root
/// copy put back after a count read what was written since the copy. Before
/// the fix the count kept those writes. Each way a copy comes back, as the
/// output batch's candidate goes through it (detach, then adopt or
/// abandon), and the take-back by copy and the expiry sweep's step back
/// (`restore_whole`).
#[test]
fn the_stale_count_bug_a_whole_root_copy_put_back_after_a_count() {
    use crate::settle::OperationChecks;
    let mut state = root();
    state.settling.checks = OperationChecks::Limits;
    let start = assert_count(&mut state, "the boundary's count");
    let write = |state: &mut ResourceState, name: &str| {
        let id = demand_id(name);
        state.undo.demands.remove(&mut state.demands, &id);
        state
            .undo
            .dirty_demands
            .insert(&mut state.dirty_demands, id);
        state.next_admitted_sequence += 1_000;
    };
    // Put back by `restore_whole`, the count kept.
    state.undo.hold_copy();
    let copy = state.clone();
    write(&mut state, "second:1");
    let counted = state.running_root_bytes().expect("the count counts");
    assert_ne!(counted, start, "the count read the writes");
    state.restore_whole(copy);
    state.undo.release_copy();
    assert_eq!(
        assert_count(&mut state, "the copy put back"),
        start,
        "the copy restores the count"
    );
    // Detached as an output batch's candidate, counted, and abandoned: the
    // count comes back to the root.
    let mut candidate = state.detach_candidate();
    write(&mut candidate, "second:2");
    let counted = candidate
        .running_root_bytes()
        .expect("the candidate's count counts");
    assert_ne!(counted, start, "the count read the candidate's writes");
    state.abandon_candidate(&mut candidate);
    assert_eq!(
        assert_count(&mut state, "the candidate abandoned"),
        start,
        "the abandoned candidate's writes leave the count"
    );
    // Detached, counted, and adopted: the root is the candidate, count and
    // all.
    let mut candidate = state.detach_candidate();
    write(&mut candidate, "second:2");
    let adopted = candidate
        .running_root_bytes()
        .expect("the candidate's count counts");
    state.adopt_candidate(candidate);
    assert_eq!(
        assert_count(&mut state, "the candidate adopted"),
        adopted,
        "the adopted candidate keeps its count"
    );
    // A count first counted from the whole root while the copy is held is
    // dropped when the copy comes back, and counted again.
    state.begin_boundary_settling(OperationChecks::Limits);
    let before = assert_count(&mut state, "a new boundary's count");
    state.begin_boundary_settling(OperationChecks::Limits);
    state.undo.hold_copy();
    let copy = state.clone();
    write(&mut state, "second:0");
    state.running_root_bytes().expect("the count counts");
    state.restore_whole(copy);
    state.undo.release_copy();
    assert!(
        state.undo.running.is_none(),
        "the count counted since the copy is dropped"
    );
    assert!(
        state.undo.dropped_count_mismatch.is_none(),
        "it agreed with its root when it was dropped"
    );
    assert_eq!(
        assert_count(&mut state, "the copy put back"),
        before,
        "the count counted again is the copy's"
    );
}

/// The root size the operation `name` measured at its check, the last time.
fn measured_at(sizes: &[(crate::ResourceOperationKey, usize)], name: &str) -> usize {
    sizes
        .iter()
        .rev()
        .find(|(key, _)| key.as_str() == name)
        .map(|(_, bytes)| *bytes)
        .unwrap_or_else(|| panic!("{name} was checked: {sizes:?}"))
}

#[test]
fn a_root_exactly_on_the_cap_settles_and_one_byte_over_is_refused_on_every_path() {
    use crate::settle::switch::measured;
    const THIRD: &str = "g142:fault:third";
    // The size the third applied pass leaves, measured under a cap of the
    // width the exact caps have (the cap is in the root), under which every
    // pass fits.
    let canonical = ResourceLimitsV1::canonical().max_state_bytes;
    let (_, sizes) = measured(|| cap_after_applied(SettlePath::Old, canonical));
    let width = cap_for(measured_at(&sizes, THIRD)).to_string().len();
    let probe = 10_usize.pow(u32::try_from(width).expect("width")) - 1;
    let (_, sizes) = measured(|| cap_after_applied(SettlePath::Old, probe));
    let at = measured_at(&sizes, THIRD);
    let on = cap_for(at);
    let over = cap_for(at - 1);
    let mut limits = ResourceLimitsV1::canonical();
    for (cap, room) in [(on, at), (over, at - 1)] {
        assert_eq!(
            cap.to_string().len(),
            width,
            "the cap {cap} has the probe's width"
        );
        limits.max_state_bytes = cap;
        assert_eq!(limits.operation_state_bytes(), room, "the cap {cap}");
    }
    for (cap, fits) in [(on, true), (over, false)] {
        let (old, old_counts) = counted(|| cap_after_applied(SettlePath::Old, cap));
        let (new, new_counts) = counted(|| cap_after_applied(SettlePath::Fast, cap));
        let (named, named_counts) = counted(|| cap_after_applied(SettlePath::Named, cap));
        assert_never_fell_back(&old, &new);
        assert_named_ran(&named_counts, &named);
        assert!(
            old_counts.full > 0 && new_counts.limits > 0,
            "{old_counts:?} {new_counts:?}"
        );
        let applied = old
            .statuses
            .iter()
            .any(|(key, status)| key == THIRD && *status == ResourceOperationStatus::Applied);
        assert_eq!(
            applied, fits,
            "the third pass at {at} bytes under the cap {cap}: {:?}",
            old.statuses
        );
        assert_eq!(
            old.skips.iter().any(|skip| skip.contains("RootLimit")),
            !fits,
            "the cap {cap} refuses the third pass only one byte over: {:?}",
            old.skips
        );
        if !fits {
            assert!(
                new_counts.log_rollbacks_limit > 0,
                "the undo log took the third pass back: {new_counts:?}"
            );
        }
        assert_same(&old, &new);
        assert_same(&old, &named);
    }
}

#[test]
fn a_running_count_one_byte_off_falls_back_and_is_recorded() {
    let old = scenario(SettlePath::Old);
    let (shifted, counts) = counted(|| {
        crate::settle::switch::with_running_bytes_shifted(|| scenario(SettlePath::Fast))
    });
    assert!(
        shifted.fallback_count > 0 && counts.named > 0,
        "the mismatch failed the fast attempt: {counts:?}"
    );
    assert!(
        shifted.fallbacks.iter().all(|fallback| fallback
            .fast_attempt
            .contains("running byte count")
            && fallback.failure.is_none()),
        "each fallback names the mismatch and settles: {:?}",
        shifted.fallbacks
    );
    // The fallback settled every boundary as the old path does.
    assert_same(&old, &shifted);
}

/// The running counts counted from the whole root in one boundary of
/// `passes` passes, after a first boundary.
fn counts_from_whole(passes: usize) -> u64 {
    with_path(SettlePath::Fast, || {
        let mut fx = run();
        fx.settle_at(days(1));
        queue_cap_passes(&mut fx, passes);
        let ((), counts) = counted(|| {
            fx.settle_at(days(1));
        });
        assert!(counts.limits > 0, "the boundary checked limits: {counts:?}");
        counts.running_counts_from_whole
    })
}

#[test]
fn a_boundary_counts_the_whole_root_a_fixed_number_of_times() {
    let few = counts_from_whole(2);
    let many = counts_from_whole(CAP_PASSES);
    // One for the fast attempt (and, in a debug build, one for each root
    // its whole-root checks settle on); never one per pass.
    assert!(few > 0, "the boundary kept a running count");
    assert_eq!(
        few, many,
        "the count from the whole root does not grow with the passes"
    );
}

// ---------------------------------------------------------------------------
// G-145: the reservation tally
// ---------------------------------------------------------------------------

/// A tally that differs at the end of each boundary fails its fast attempt,
/// which falls back and is counted. The test switch makes only a tally
/// still kept at the end differ: it says nothing about a tally dropped
/// earlier in the boundary, which
/// [`a_tally_or_count_dropped_with_a_stale_value_fails_the_boundary_end`]
/// covers (review r1, nit 4).
#[test]
fn a_reservation_tally_that_differs_falls_back_and_is_counted() {
    let old = scenario(SettlePath::Old);
    let (shifted, counts) = counted(|| {
        crate::settle::switch::with_reserved_tally_shifted(|| scenario(SettlePath::Fast))
    });
    assert!(
        shifted.tally_mismatches > 0 && counts.named > 0,
        "the mismatch failed the fast attempt: {counts:?}"
    );
    assert_eq!(
        shifted.tally_mismatches, shifted.fallback_count,
        "each mismatch is counted beside the fallback it causes"
    );
    assert!(
        shifted.fallbacks.iter().all(|fallback| fallback
            .fast_attempt
            .contains("reservation tally")
            && fallback.failure.is_none()),
        "each fallback names the mismatch and settles: {:?}",
        shifted.fallbacks
    );
    // The fallback settled every boundary as the old path does.
    assert_same(&old, &shifted);
}

/// What settling one operation gave, for a failure message, and whether it
/// applied.
fn settled_as(result: &Result<crate::OperationSettlement, crate::ResourceError>) -> (String, bool) {
    match result {
        Ok(crate::OperationSettlement::Settled(outcome)) => (
            format!("{:?}", outcome.status),
            outcome.status == ResourceOperationStatus::Applied,
        ),
        Ok(crate::OperationSettlement::NoRoom(_)) => ("no room".to_owned(), false),
        Err(error) => (format!("error: {error}"), false),
    }
}

#[test]
fn the_reservation_tally_is_never_state_and_the_slow_path_never_reads_it() {
    use crate::settle::OperationChecks;
    let (_, mut state) = lease_reads(SettlePath::Fast);
    state.begin_boundary_settling(OperationChecks::Limits);
    let bytes = serde_json::to_vec(&state).expect("the root encodes");
    let digest = crate::canonical_digest("g145:test:root", &state).expect("the root digests");
    // Built: the encoding, the digest and equality are the root's.
    assert!(
        state.sync_reserved_tally().expect("the tally builds"),
        "the fast path keeps a tally"
    );
    assert!(state.undo.tally.is_some(), "the tally is kept");
    assert_eq!(
        serde_json::to_vec(&state).expect("the root encodes"),
        bytes,
        "the tally is never encoded"
    );
    assert_eq!(
        crate::canonical_digest("g145:test:root", &state).expect("the root digests"),
        digest,
        "the tally is never hashed"
    );
    // Dropped: a clone has none, and is equal.
    let clone = state.clone();
    assert!(clone.undo.tally.is_none(), "a clone has no tally");
    assert_eq!(clone, state, "the tally is never compared");
    // The slow paths never read it, nor the requester index (CM Design,
    // fix round 1, and G-146): a spoiled tally and an index without a
    // demand change nothing there.
    let later = days(400);
    for checks in [OperationChecks::Named, OperationChecks::Full] {
        let mut spoiled = state.clone();
        spoiled.settling.checks = OperationChecks::Limits;
        assert!(spoiled.sync_reserved_tally().expect("the tally builds"));
        spoiled
            .undo
            .tally
            .as_mut()
            .expect("the tally is kept")
            .poison();
        spoiled.settling.checks = checks;
        spoiled.settling.requesters = Some(std::collections::BTreeMap::new());
        let mut plain = state.clone();
        plain.settling.checks = checks;
        let request = ResourceAllocationRequestV1 {
            operation_key: key("g145:slow:pass"),
            expected_state_revision: state.state_revision,
            at: later,
            candidate_limit: 3,
        };
        let (from_spoiled, counts) = counted(|| {
            crate::settle::switch::with_requester_index_poisoned(|| {
                settled_as(&spoiled.settle_authorized_allocation(&holder(SECOND), &request, later))
            })
        });
        assert_eq!(
            counts.remainder_index_reads, 0,
            "{checks:?}: the remainder is read from every demand"
        );
        let from_plain =
            settled_as(&plain.settle_authorized_allocation(&holder(SECOND), &request, later));
        assert_eq!(from_spoiled, from_plain, "{checks:?}: the same result");
        assert_eq!(
            serde_json::to_vec(&spoiled).expect("the root encodes"),
            serde_json::to_vec(&plain).expect("the root encodes"),
            "{checks:?}: the same root"
        );
    }
}

/// Requires the tally of `state` to equal a read of every reservation, and
/// its running byte count, when it keeps one, the split copy's, after
/// `step`: a step may leave no count, so that the next operation's limit
/// check counts it first (review r1, S1). No tally or count dropped since
/// the boundary began differed from its root.
fn assert_tally(state: &mut ResourceState, step: &str) {
    assert_eq!(
        (
            &state.undo.dropped_tally_mismatch,
            &state.undo.dropped_count_mismatch
        ),
        (&None, &None),
        "nothing dropped differed, after {step}"
    );
    assert!(
        state
            .sync_reserved_tally()
            .unwrap_or_else(|error| panic!("the tally reads after {step}: {error}")),
        "the fast path keeps a tally after {step}"
    );
    state.assert_reserved_tally();
    let scanned = state
        .reserved_by_account()
        .unwrap_or_else(|error| panic!("the reservations read after {step}: {error}"));
    let active = state.active_reservation_count();
    let tally = state.undo.tally.as_deref().expect("the tally is kept");
    for (account, held) in &scanned {
        assert_eq!(tally.reserved(account), *held, "{account:?} after {step}");
    }
    assert_eq!(tally.active(), active, "the active count after {step}");
    if state.undo.running.is_some() {
        assert_count(state, step);
    }
}

/// The amount [`shift_reservation`] moves.
const RESERVATION_SHIFT: u64 = 1_000_000_000;

/// Moves [`RESERVATION_SHIFT`] onto reservation `id` of `state`, or, with
/// `back`, off it: a write through the reservations' log, outside any
/// operation.
fn shift_reservation(state: &mut ResourceState, id: &crate::ResourceReservationId, back: bool) {
    let reservation = state
        .undo
        .reservations
        .get_mut(&mut state.reservations, id)
        .expect("the reservation is held");
    if back {
        reservation.quantity -= RESERVATION_SHIFT;
    } else {
        reservation.quantity += RESERVATION_SHIFT;
    }
}

/// The active reservations of `state`.
fn active_reservations(state: &ResourceState) -> Vec<crate::ResourceReservationId> {
    state
        .reservations
        .iter()
        .filter(|(_, reservation)| reservation.status == crate::ReservationStatus::Active)
        .map(|(id, _)| id.clone())
        .collect()
}

/// An active reservation of `state`, after a pass of each requester on day
/// 400 until one reserves.
fn reserve_one(state: &mut ResourceState) -> crate::ResourceReservationId {
    let later = days(400);
    for (n, requester) in REQUESTERS.into_iter().enumerate() {
        if let Some(id) = active_reservations(state).into_iter().next() {
            return id;
        }
        let request = ResourceAllocationRequestV1 {
            operation_key: key(&format!("g145:reserve:{n}")),
            expected_state_revision: state.state_revision,
            at: later,
            candidate_limit: 3,
        };
        let _ = state.settle_authorized_allocation(&holder(requester), &request, later);
    }
    active_reservations(state)
        .into_iter()
        .next()
        .expect("a pass reserved")
}

/// Review r1, N1: a tally or a count that went stale and was dropped in the
/// middle of the boundary, before its end could compare it, is compared
/// before the drop, and the end of the boundary reports the difference
/// (which fails the fast attempt: the plugin counts it and falls back). The
/// stale value comes from CM Design's missed-note hook.
#[test]
fn a_tally_or_count_dropped_with_a_stale_value_fails_the_boundary_end() {
    use crate::settle::OperationChecks;
    use crate::settle::switch::with_missed_note;
    let (_, mut state) = lease_reads(SettlePath::Fast);
    state.begin_boundary_settling(OperationChecks::Limits);
    let id = reserve_one(&mut state);
    // An output batch's candidate whose tally went stale, abandoned.
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    let mut candidate = state.detach_candidate();
    with_missed_note(|| shift_reservation(&mut candidate, &id, false));
    state.abandon_candidate(&mut candidate);
    assert!(
        state.undo.tally.is_none(),
        "the abandoned candidate's tally is dropped"
    );
    // A tally built again agrees with the root; only the compare before the
    // drop saw the difference, and the end of the boundary reports it.
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    assert_eq!(
        state.reserved_tally_difference().expect("the tally reads"),
        None,
        "the new tally agrees"
    );
    let reported = state
        .compare_reserved_tally()
        .expect("the tally reads")
        .expect("the end of the boundary reports the dropped tally's difference");
    assert!(
        reported.contains("reservation tally") && reported.contains("before it was dropped"),
        "{reported}"
    );
    // The next boundary starts afresh.
    state.begin_boundary_settling(OperationChecks::Limits);
    assert_eq!(state.compare_reserved_tally().expect("reads"), None);
    // A count counted from the whole root while a copy is held, and the
    // tally, both gone stale, put back with the copy: both are dropped.
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    state.undo.hold_copy();
    let copy = state.clone();
    state.running_root_bytes().expect("the count counts");
    with_missed_note(|| shift_reservation(&mut state, &id, false));
    state.restore_whole(copy);
    state.undo.release_copy();
    assert!(
        state.undo.running.is_none() && state.undo.tally.is_none(),
        "the copy put back drops the count and the tally"
    );
    assert_count(&mut state, "the count counted again");
    // Review r2, N1 (a): the count's difference ends the attempt, and the
    // tally's is still handed over to be counted, once.
    let (tally, compared) = state.compare_at_boundary_end();
    let error = compared.expect_err("the dropped count's difference ends the attempt");
    assert!(error.to_string().contains("running byte count"), "{error}");
    assert!(
        tally
            .as_deref()
            .is_some_and(|difference| difference.contains("reservation tally")),
        "the end of the boundary hands over the dropped tally's difference: {tally:?}"
    );
    assert_eq!(
        state.undo.dropped_tally_mismatch, None,
        "it is handed over once"
    );
}

/// CM Design, fix round 2 (review r2, N1 (a)): in one boundary a running
/// count difference ends the fast attempt while the tally differs as
/// well. Afterwards each counter reads exactly 1: one fallback and one
/// tally mismatch. Before the fix the count's error ended the attempt
/// before the tally was compared, and no tally mismatch was counted.
#[test]
fn a_count_difference_that_ends_the_attempt_still_counts_the_tally_difference() {
    use crate::settle::switch::{with_reserved_tally_shifted, with_running_bytes_shifted};
    with_path(SettlePath::Fast, || {
        let mut fx = run();
        fx.settle_at(days(1));
        let revision = fx.state().state_revision;
        pass(&mut fx, SECOND, "g145:both:pass", revision, 3);
        with_running_bytes_shifted(|| with_reserved_tally_shifted(|| fx.settle_at(days(1))));
        let diagnostics = fx.run.plugin_host_diagnostics();
        assert_eq!(
            resource_settle_fallback_count(diagnostics),
            1,
            "one fallback"
        );
        assert_eq!(
            diagnostics.count(
                crate::PLUGIN_NAME,
                crate::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC
            ),
            1,
            "one tally mismatch, beside it"
        );
        let fallbacks = resource_settle_fallbacks(diagnostics);
        assert!(
            fallbacks.iter().all(
                |fallback| fallback.fast_attempt.contains("running byte count")
                    && fallback.failure.is_none()
            ),
            "the count's difference ended the attempt: {fallbacks:?}"
        );
    });
}

/// What [`failed_boundary`] left.
#[derive(Debug)]
struct FailedBoundary {
    settled: bool,
    tally_mismatches: u64,
    index_mismatches: u64,
    fallback_count: u64,
    fallbacks: Vec<ResourceSettleFallback>,
}

/// Settles the broken boundary's passes as a release build settles them,
/// with `fault` armed for the second; with `missed_note`, the first
/// reservation they write misses its note, so that the boundary's tally is
/// wrong from the first pass on (its running count is not: the first pass
/// counts it from the whole root after that write); with `gap`, the
/// boundary's requester index misses that demand (G-146).
fn failed_boundary(missed_note: bool, gap: Option<&str>, fault: Fault) -> FailedBoundary {
    use crate::settle::switch::{with_index_gap, with_missed_note, with_release_compares};
    with_path(SettlePath::Fast, || {
        let mut fx = run();
        fx.settle_at(days(1));
        queue_broken(&mut fx, BROKEN.len());
        let mut settle = || {
            let mut settle = || with_release_compares(|| fx.try_settle_at(days(1)).is_ok());
            match gap {
                Some(name) => with_index_gap(demand_id(name), settle),
                None => settle(),
            }
        };
        let settled = with_release_checks(true, || {
            with_fault(key("g142:fault:second"), fault, || {
                if missed_note {
                    with_missed_note(&mut settle)
                } else {
                    settle()
                }
            })
        });
        let diagnostics = fx.run.plugin_host_diagnostics();
        let counted = |name| diagnostics.count(crate::PLUGIN_NAME, name);
        FailedBoundary {
            settled,
            tally_mismatches: counted(crate::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC),
            index_mismatches: counted(crate::RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC),
            fallback_count: resource_settle_fallback_count(diagnostics),
            fallbacks: resource_settle_fallbacks(diagnostics),
        }
    })
}

/// G-147 (CM Design): a fast attempt that fails for another reason, before
/// the end of its boundary compares anything, with a wrong tally still
/// held. The fallback drops the tally with the attempt's root, and the
/// tally is compared first: its counter reads exactly 1. A running count
/// that is wrong as well is named in the fallback's record after what ended
/// the attempt, and one that is right is not named. Before the fix the
/// counter read 0.
#[test]
fn a_wrong_tally_is_counted_when_the_attempt_fails_for_another_reason() {
    use crate::settle::switch::with_running_bytes_shifted;
    let fail = || failed_boundary(true, None, Fault::DanglingDirtyDemand);
    for wrong_count in [false, true] {
        let failed = if wrong_count {
            with_running_bytes_shifted(fail)
        } else {
            fail()
        };
        assert!(!failed.settled, "the broken invariant fails the boundary");
        assert_eq!(
            (
                failed.fallback_count,
                failed.tally_mismatches,
                failed.index_mismatches
            ),
            (1, 1, 0),
            "one fallback, one tally mismatch, a right index: {failed:?}"
        );
        let attempt = &failed.fallbacks[0].fast_attempt;
        let reason = attempt.find("dirty indexes differ from hot state");
        let count = attempt.find("G-144: the running byte count");
        assert!(
            reason.is_some() && !attempt.contains("G-145"),
            "the other reason ended the attempt: {attempt}"
        );
        assert_eq!(count.is_some(), wrong_count, "the count: {attempt}");
        assert!(count.is_none() || reason < count, "in order: {attempt}");
    }
}

/// G-147 (CM Design): an attempt that fails in the middle of an operation
/// leaves the root half written, with the operation's reservations and its
/// archive candidate. Before its outcome is recorded the root does not
/// encode, so only the tally is compared; right after, it does, and the
/// running count is compared as well. A tally and a count that are right
/// about that root report no difference, so the counter never reads a fault
/// that is not there.
#[test]
fn an_attempt_that_fails_in_the_middle_of_an_operation_reports_no_difference() {
    for fault in [Fault::StopsMidway, Fault::StopsRecorded] {
        stopped_operation_reports_no_difference(fault);
    }
}

fn stopped_operation_reports_no_difference(fault: Fault) {
    use crate::settle::OperationChecks;
    let recorded = fault == Fault::StopsRecorded;
    let later = days(400);
    let (_, start) = lease_reads(SettlePath::Fast);
    let mut reserved = 0;
    for (n, requester) in REQUESTERS.into_iter().enumerate() {
        let mut state = start.clone();
        state.begin_boundary_settling(OperationChecks::Limits);
        assert!(state.sync_reserved_tally().expect("the tally builds"));
        state.running_root_bytes().expect("the count counts");
        let operation = key(&format!("g147:midway:{n}"));
        let request = ResourceAllocationRequestV1 {
            operation_key: operation.clone(),
            expected_state_revision: state.state_revision,
            at: later,
            candidate_limit: 3,
        };
        let stopped = with_fault(operation.clone(), fault, || {
            state.settle_authorized_allocation(&holder(requester), &request, later)
        });
        assert!(
            stopped.is_err_and(|error| error.to_string().contains("stopped midway")),
            "the operation fails in its middle"
        );
        assert!(
            state.outcomes.contains_key(&operation) == recorded
                && state.terminal_archive_candidates.len()
                    > start.terminal_archive_candidates.len(),
            "the root is half written"
        );
        assert!(
            state.undo.tally.is_some() && state.undo.running.is_some(),
            "both are still held"
        );
        assert_eq!(
            state.encoded_root_bytes_by_copy().is_ok(),
            recorded,
            "the count is compared where the root encodes: {fault:?}"
        );
        reserved += usize::from(state.reservations != start.reservations);
        assert_eq!(
            state.compare_before_fallback(),
            crate::undo::FallbackDifferences::default(),
            "the pass of requester {requester}"
        );
    }
    assert!(reserved > 0, "a pass wrote reservations before it stopped");
    // The same through the plugin: one fallback, and nothing counted.
    let failed = failed_boundary(false, None, fault);
    assert!(!failed.settled, "the stopped operation fails the boundary");
    assert_eq!(
        (
            failed.fallback_count,
            failed.tally_mismatches,
            failed.index_mismatches
        ),
        (1, 0, 0),
        "{failed:?}"
    );
    let attempt = &failed.fallbacks[0].fast_attempt;
    assert!(
        attempt.contains("stopped midway")
            && !attempt.contains("G-144")
            && !attempt.contains("G-145")
            && !attempt.contains("G-146"),
        "the record names what ended the attempt, and no difference: {attempt}"
    );
}

/// G-146 (CM Design's exit): on the route a release build takes, with one
/// demand missing from the requester index, the fast attempt would choose
/// the wrong candidates. The boundary counts one index mismatch, falls back
/// once, and leaves the same bytes as the per-operation path. Before the
/// fix a release build kept the wrong result and counted nothing.
#[test]
fn a_requester_index_that_misses_a_demand_falls_back_and_is_counted() {
    use crate::settle::OperationChecks;
    use crate::settle::switch::{with_index_gap, with_release_compares};
    let missing = || demand_id("second:0");
    // The pass alone, on a root: the index changes what it settles.
    let request = |state: &ResourceState| ResourceAllocationRequestV1 {
        operation_key: key("g146:pass"),
        expected_state_revision: state.state_revision,
        at: days(1),
        candidate_limit: 3,
    };
    let settle_on = |gap: bool| {
        let mut state = root();
        if gap {
            with_index_gap(missing(), || {
                state.begin_boundary_settling(OperationChecks::Limits);
            });
        } else {
            state.begin_boundary_settling(OperationChecks::Limits);
        }
        let request = request(&state);
        with_release_checks(true, || {
            with_release_compares(|| {
                state
                    .settle_authorized_allocation(&holder(SECOND), &request, days(1))
                    .expect("the pass settles");
            });
        });
        state
    };
    let (mut right, mut wrong) = (settle_on(false), settle_on(true));
    assert_ne!(right, wrong, "the pass settles other demands");
    assert_eq!(right.compare_requester_index(), None, "a right index");
    let difference = wrong
        .compare_requester_index()
        .expect("the missing demand is a difference");
    assert!(difference.contains(missing().as_str()), "{difference}");
    assert_eq!(
        wrong.compare_requester_index(),
        None,
        "a difference is reported once"
    );
    // The boundary, through the plugin.
    let boundary = |path: SettlePath, gap: bool| {
        with_path(path, || {
            let mut fx = run();
            let mut trace = Trace::default();
            trace.settle(&mut fx, days(1));
            let revision = fx.state().state_revision;
            pass(&mut fx, SECOND, "g146:pass", revision, 3);
            let mut settle = || trace.settle(&mut fx, days(1));
            if gap {
                with_release_checks(true, || {
                    with_release_compares(|| with_index_gap(missing(), settle));
                });
            } else {
                settle();
            }
            trace.finish(&fx)
        })
    };
    let old = boundary(SettlePath::Old, false);
    let fell_back = boundary(SettlePath::Fast, true);
    assert_eq!(
        (
            fell_back.index_mismatches,
            fell_back.fallback_count,
            fell_back.tally_mismatches
        ),
        (1, 1, 0),
        "one mismatch and one fallback: {:?}",
        fell_back.fallbacks
    );
    let fallback = &fell_back.fallbacks[0];
    assert!(
        fallback.fast_attempt.contains("G-146")
            && fallback.fast_attempt.contains(missing().as_str())
            && fallback.failure.is_none(),
        "the fallback names the demand and settles: {fallback:?}"
    );
    assert_same(&old, &fell_back);
}

/// G-146, G-147: a boundary whose only pass the byte cap refuses writes
/// nothing, and a wrong index, a wrong tally or a wrong count may be why.
/// Each is compared all the same: one fallback, one mismatch for the index
/// and the tally, the count named in the record, and the skip of the
/// per-operation path.
#[test]
fn a_boundary_that_changes_nothing_still_compares_its_index_tally_and_count() {
    use crate::settle::switch::{
        with_index_gap, with_release_compares, with_reserved_tally_shifted,
        with_running_bytes_shifted,
    };
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Wrong {
        Nothing,
        Index,
        Tally,
        Count,
    }
    // The root's size after a boundary at day 1 with the pass and without.
    let size = |passes: bool| {
        with_path(SettlePath::Old, || {
            let mut fx = run();
            fx.settle_at(days(1));
            if passes {
                let revision = fx.state().state_revision;
                pass(&mut fx, SECOND, "g147:refused:pass", revision, 3);
            }
            fx.settle_at(days(1));
            root_bytes(&fx)
        })
    };
    let cap = cap_between(size(false), size(true));
    let boundary = |path: SettlePath, wrong: Wrong| {
        with_path(path, || {
            let mut fx = run_of(root_under(tight_limits(None, Some(cap))));
            let mut trace = Trace::default();
            trace.settle(&mut fx, days(1));
            let before = fx.state().state_revision;
            pass(&mut fx, SECOND, "g147:refused:pass", before, 3);
            let mut settle = || {
                with_release_checks(true, || {
                    with_release_compares(|| trace.settle(&mut fx, days(1)));
                });
            };
            match wrong {
                Wrong::Nothing => settle(),
                Wrong::Index => with_index_gap(demand_id("custodian:0"), settle),
                Wrong::Tally => with_reserved_tally_shifted(settle),
                Wrong::Count => with_running_bytes_shifted(settle),
            }
            assert_eq!(
                fx.state().state_revision,
                before,
                "the boundary writes nothing"
            );
            trace.finish(&fx)
        })
    };
    let old = boundary(SettlePath::Old, Wrong::Nothing);
    assert!(
        old.skips.iter().any(|skip| skip.contains("RootLimit")),
        "the cap refuses the pass: {:?}",
        old.skips
    );
    for wrong in [Wrong::Nothing, Wrong::Index, Wrong::Tally, Wrong::Count] {
        let new = boundary(SettlePath::Fast, wrong);
        assert_eq!(
            (
                new.index_mismatches,
                new.tally_mismatches,
                new.fallback_count
            ),
            (
                u64::from(wrong == Wrong::Index),
                u64::from(wrong == Wrong::Tally),
                u64::from(wrong != Wrong::Nothing)
            ),
            "{wrong:?}: {:?}",
            new.fallbacks
        );
        assert_eq!(
            new.fallbacks
                .iter()
                .any(|fallback| fallback.fast_attempt.contains("running byte count")),
            wrong == Wrong::Count,
            "{wrong:?}: {:?}",
            new.fallbacks
        );
        assert_same(&old, &new);
    }
}

/// G-146: a wrong index is counted once when the attempt fails before the
/// boundary compares it (an operation stopped midway), and once when it is
/// the index that ends an attempt whose tally is wrong as well.
#[test]
fn a_wrong_index_is_counted_once_whatever_ends_the_attempt() {
    let early = failed_boundary(false, Some("custodian:0"), Fault::StopsMidway);
    assert!(!early.settled, "the stopped operation fails the boundary");
    assert_eq!(
        (
            early.fallback_count,
            early.index_mismatches,
            early.tally_mismatches
        ),
        (1, 1, 0),
        "{early:?}"
    );
    assert!(
        early.fallbacks[0].fast_attempt.contains("stopped midway")
            && !early.fallbacks[0].fast_attempt.contains("G-146"),
        "the operation ended the attempt: {early:?}"
    );
    let both = failed_boundary(true, Some("custodian:0"), Fault::DanglingDirtyDemand);
    assert!(!both.settled, "the broken invariant fails the boundary");
    assert_eq!(
        (
            both.fallback_count,
            both.index_mismatches,
            both.tally_mismatches
        ),
        (1, 1, 1),
        "{both:?}"
    );
    assert!(
        both.fallbacks[0].fast_attempt.contains("G-146"),
        "the index ended the attempt: {both:?}"
    );
}

/// G-146: an index that lists a demand the root does not hold, or lists one
/// under another requester, differs as much as one that misses a demand.
#[test]
fn an_index_entry_that_no_demand_of_its_requester_backs_is_a_difference() {
    use crate::settle::OperationChecks;
    for (requester, name) in [(OUTSIDER, "outsider:none"), (OUTSIDER, "second:1")] {
        let mut state = root();
        state.begin_boundary_settling(OperationChecks::Limits);
        state
            .settling
            .requesters
            .as_mut()
            .expect("the fast attempt keeps an index")
            .entry(holder(requester))
            .or_default()
            .insert(demand_id(name));
        let difference = state
            .compare_requester_index()
            .unwrap_or_else(|| panic!("{name} under {requester} is a difference"));
        assert!(
            difference.contains(demand_id(name).as_str()),
            "{difference}"
        );
    }
    // The fallback keeps no index, so it has nothing to compare.
    let mut state = root();
    state.begin_boundary_settling(OperationChecks::Named);
    assert!(state.settling.requesters.is_none(), "no index");
    assert_eq!(state.compare_requester_index(), None);
}

/// The index compare's cost at the settle bench's accepted sizes (one
/// requester a demand), each sample with a cold cache: CM Design's exit is
/// 0.48 ms at 512 demands and 2.0 ms at 2,048, 1 % of the accepted boundary.
/// Then the end compares' cost on the same root with a tally and a count
/// kept, which a boundary that changes nothing also pays since 0.35.0 when
/// the byte cap refused an operation (G-147).
/// It prints and asserts nothing about time. Run it by hand in a release
/// build: `cargo test --release -p canwu-resource --lib -- --ignored
/// --nocapture the_index_compare_costs`.
#[test]
#[ignore = "a measurement: run by hand in a release build"]
fn the_index_compare_costs() {
    use crate::settle::OperationChecks;
    const SAMPLES: usize = 31;
    /// Larger than a desktop's last cache level.
    const SPILL_BYTES: usize = 256 << 20;
    let mut spill = vec![0_u8; SPILL_BYTES];
    for count in [512_u64, 2_048] {
        let mut state = root();
        state.demands = (0..count)
            .map(|n| {
                let demand = demand(&format!("cost:{n:06}"), 10_000 + n, 1, days(3_650));
                (demand.id.clone(), demand)
            })
            .collect();
        let mut samples: Vec<_> = (0..SAMPLES)
            .map(|_| {
                state.begin_boundary_settling(OperationChecks::Limits);
                for byte in spill.iter_mut().step_by(64) {
                    *byte = byte.wrapping_add(1);
                }
                let started = std::time::Instant::now();
                let difference = std::hint::black_box(state.compare_requester_index());
                let spent = started.elapsed();
                assert_eq!(difference, None, "the index is right");
                spent
            })
            .collect();
        std::hint::black_box(&spill);
        samples.sort();
        println!(
            "G-146: {count} demands: median {:?}, worst {:?} of {SAMPLES}",
            samples[SAMPLES / 2],
            samples[SAMPLES - 1]
        );
        let mut samples: Vec<_> = (0..SAMPLES)
            .map(|_| {
                state.begin_boundary_settling(OperationChecks::Limits);
                assert!(state.sync_reserved_tally().expect("the tally builds"));
                state.running_root_bytes().expect("the count counts");
                for byte in spill.iter_mut().step_by(64) {
                    *byte = byte.wrapping_add(1);
                }
                let started = std::time::Instant::now();
                let (tally, compared) = std::hint::black_box(state.compare_at_boundary_end());
                let spent = started.elapsed();
                assert_eq!(tally, None, "the tally is right");
                compared.expect("the count is right");
                spent
            })
            .collect();
        std::hint::black_box(&spill);
        samples.sort();
        println!(
            "G-147: {count} demands, a root of {} bytes: median {:?}, worst {:?} of {SAMPLES}",
            state
                .encoded_root_bytes_by_copy()
                .expect("the root encodes"),
            samples[SAMPLES / 2],
            samples[SAMPLES - 1]
        );
    }
}

/// A wrong tally with nothing else broken: the end of the boundary
/// compares it, and the fallback does not count it again.
#[test]
fn a_wrong_tally_the_boundary_end_reported_is_not_counted_again_at_the_fallback() {
    use crate::settle::OperationChecks;
    // The boundary settles on the fallback, which debug builds refuse
    // unless a test forced it, so the compares are made on a root.
    let (_, mut state) = lease_reads(SettlePath::Fast);
    state.begin_boundary_settling(OperationChecks::Limits);
    let id = reserve_one(&mut state);
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    state.running_root_bytes().expect("the count counts");
    crate::settle::switch::with_missed_note(|| shift_reservation(&mut state, &id, false));
    let (tally, compared) = state.compare_at_boundary_end();
    assert!(
        tally.is_some() && compared.is_err(),
        "the end of the boundary reports both: {tally:?}, {compared:?}"
    );
    assert_eq!(
        state.compare_before_fallback(),
        crate::undo::FallbackDifferences::default(),
        "each difference is reported once"
    );
    // The next boundary compares both again.
    state.begin_boundary_settling(OperationChecks::Limits);
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    state.running_root_bytes().expect("the count counts");
    crate::settle::switch::with_missed_note(|| shift_reservation(&mut state, &id, true));
    let differences = state.compare_before_fallback();
    let named = |difference: &Option<String>| {
        difference
            .as_deref()
            .is_some_and(|difference| difference.contains("when the fast attempt failed"))
    };
    assert!(
        named(&differences.tally) && named(&differences.count) && differences.index.is_none(),
        "{differences:?}"
    );
    // A difference kept when a tally was dropped earlier in the boundary is
    // handed over the same way when the attempt then fails, and once.
    state.begin_boundary_settling(OperationChecks::Limits);
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    let mut candidate = state.detach_candidate();
    crate::settle::switch::with_missed_note(|| shift_reservation(&mut candidate, &id, false));
    state.abandon_candidate(&mut candidate);
    let differences = state.compare_before_fallback();
    assert!(
        differences
            .tally
            .as_deref()
            .is_some_and(|difference| difference.contains("before it was dropped"))
            && differences.count.is_none()
            && differences.index.is_none(),
        "{differences:?}"
    );
    assert_eq!(
        state.compare_before_fallback(),
        crate::undo::FallbackDifferences::default(),
        "it is handed over once"
    );
}

/// Review r2, nit 3 and N1 (b): the tally's own drop site, a sync that
/// overflows where a read of every reservation does not (`fill`, a
/// test-only hook, puts the tally's sum on one account at `u64::MAX`). The
/// sync keeps a difference and drops the tally. At the end compare's own
/// sync, the difference it keeps is reported, not the overflow.
#[test]
fn a_tally_that_overflows_where_the_reservations_read_is_a_difference() {
    use crate::settle::OperationChecks;
    let (_, mut state) = lease_reads(SettlePath::Fast);
    state.begin_boundary_settling(OperationChecks::Limits);
    let id = reserve_one(&mut state);
    let account = state.reservations[&id].account.clone();
    // At an allocation's sync.
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    state
        .undo
        .tally
        .as_mut()
        .expect("the tally is kept")
        .fill(&account);
    shift_reservation(&mut state, &id, false);
    let error = state
        .sync_reserved_tally()
        .expect_err("the filled tally overflows");
    assert!(matches!(error, crate::ResourceError::Overflow), "{error}");
    assert!(state.undo.tally.is_none(), "the failed tally is dropped");
    let kept = state
        .undo
        .dropped_tally_mismatch
        .clone()
        .expect("the sync kept a difference");
    assert!(kept.contains("reservation tally failed"), "{kept}");
    // A tally built again agrees; the end compares hand over the kept one.
    shift_reservation(&mut state, &id, true);
    assert!(state.sync_reserved_tally().expect("the tally builds again"));
    assert_eq!(
        state.reserved_tally_difference().expect("the tally reads"),
        None
    );
    let (tally, compared) = state.compare_at_boundary_end();
    compared.expect("nothing else ends the attempt");
    assert_eq!(tally, Some(kept), "the kept difference is handed over");
    // At the end compare's own sync (N1 (b)): the difference, not the
    // overflow.
    state.begin_boundary_settling(OperationChecks::Limits);
    assert!(state.sync_reserved_tally().expect("the tally builds"));
    state
        .undo
        .tally
        .as_mut()
        .expect("the tally is kept")
        .fill(&account);
    shift_reservation(&mut state, &id, false);
    let (tally, compared) = state.compare_at_boundary_end();
    compared.expect("the overflow does not end the attempt as itself");
    assert!(
        tally
            .as_deref()
            .is_some_and(|difference| difference.contains("reservation tally failed")),
        "the end compare reports the kept difference: {tally:?}"
    );
}

/// Review r2, nit 3: the count's own drop site, a count that fails where
/// the split copy counts (`with_failed_count`, a test-only hook, fails it
/// once). The count is dropped, the difference kept, and the end compares
/// report it.
#[test]
fn a_count_that_fails_where_the_copy_counts_is_a_difference() {
    use crate::settle::switch::with_failed_count;
    let mut state = root();
    state.settling.checks = crate::settle::OperationChecks::Limits;
    assert_count(&mut state, "the boundary's count");
    let error =
        with_failed_count(|| state.running_root_bytes()).expect_err("the armed count fails");
    assert!(error.to_string().contains("unit test"), "{error}");
    assert!(state.undo.running.is_none(), "the failed count is dropped");
    let kept = state
        .undo
        .dropped_count_mismatch
        .clone()
        .expect("a difference is kept");
    assert!(kept.contains("running byte count failed"), "{kept}");
    assert_count(&mut state, "the count counted again");
    let (tally, compared) = state.compare_at_boundary_end();
    assert_eq!(tally, None, "no tally is kept");
    let error = compared.expect_err("the kept difference ends the attempt");
    assert!(
        error.to_string().contains("running byte count failed"),
        "{error}"
    );
}

/// CM Design's missed-note shape (fix round 1), on `state` in the middle of
/// [`tally_property`]: one write to an active reservation misses its note
/// (the fault hook), so neither the tally nor the running count reads it.
/// The per-step compares find the drift at that step; a later write to the
/// same reservation corrects it, after which the end-of-boundary compares
/// alone pass. That last part is why the per-step checks exist: drift that
/// a later write corrects is caught only by them (the debug builds'
/// per-operation asserts, and this test), never by the release guard.
/// `false` when `state` has no active reservation yet.
fn missed_note_then_correcting_write(
    state: &mut ResourceState,
    rng: &mut SplitMix,
    log: &[String],
) -> bool {
    use crate::settle::switch::with_missed_note;
    let active = active_reservations(state);
    if active.is_empty() {
        return false;
    }
    let id = active[usize::try_from(rng.below(active.len() as u64)).expect("index")].clone();
    let fail = log.join("\n");
    assert!(
        state.sync_reserved_tally().expect("the tally reads"),
        "the fast path keeps a tally: {fail}"
    );
    state
        .running_root_bytes()
        .unwrap_or_else(|error| panic!("the count counts: {error}\n{fail}"));
    with_missed_note(|| shift_reservation(state, &id, false));
    // The per-step checks themselves find the drift, at the step of the
    // missed note (review r2, nit 4): the tally's, then the count's.
    let tally_check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_tally(state, "a missed note");
    }));
    assert!(
        tally_check.is_err(),
        "the step's tally check finds the drift: {fail}"
    );
    let count_check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_count(state, "a missed note")
    }));
    assert!(
        count_check.is_err(),
        "the step's count check finds the drift: {fail}"
    );
    // A later write to the same reservation corrects both, and the
    // end-of-boundary compares alone would pass.
    shift_reservation(state, &id, true);
    assert_eq!(
        state.compare_reserved_tally().expect("the tally reads"),
        None,
        "the correcting write heals the tally: {fail}"
    );
    state
        .compare_running_root_bytes()
        .unwrap_or_else(|error| panic!("the correcting write heals the count: {error}\n{fail}"));
    true
}

/// One random operation on `state` at `at`, under a new key: a pass at the
/// revision it settles at, a stale pass, a cancel of a demand, or a pass
/// taken back by a forced room shortage or `NoRoom(RootLimit)`. Returns
/// what it was and gave, and whether it applied.
fn random_tally_operation(
    state: &mut ResourceState,
    rng: &mut SplitMix,
    at: SimTime,
    keys: &mut u64,
) -> (String, bool) {
    use crate::undo::{Route, sweep};
    *keys += 1;
    let name = format!("g145:tally:{keys}");
    let requester = rng.pick(&REQUESTERS);
    let pass = |state: &ResourceState, ahead: u64, limit: u64| ResourceAllocationRequestV1 {
        operation_key: key(&name),
        expected_state_revision: plus(state.state_revision, ahead),
        at,
        candidate_limit: usize::try_from(limit).expect("limit"),
    };
    let (what, result) = match rng.below(6) {
        0..=2 => {
            let request = pass(state, 0, 1 + rng.below(3));
            (
                format!("pass {name} of {requester}"),
                state.settle_authorized_allocation(&holder(requester), &request, at),
            )
        }
        3 => {
            let request = pass(state, 100, 2);
            (
                format!("stale pass {name} of {requester}"),
                state.settle_authorized_allocation(&holder(requester), &request, at),
            )
        }
        4 => {
            let ids: Vec<ResourceDemandId> = state.demands.keys().cloned().collect();
            if ids.is_empty() {
                return ("no demand to cancel".to_owned(), false);
            }
            let id = ids[usize::try_from(rng.below(ids.len() as u64)).expect("index")].clone();
            let revision = state.demands[&id].revision;
            let expected = if rng.below(4) == 0 {
                plus(revision, 1)
            } else {
                revision
            };
            let request = ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
                operation_key: key(&name),
                demand: id.clone(),
                expected_demand_revision: expected,
            });
            (
                format!("cancel {id:?} as {name}"),
                state.settle_operation(&request),
            )
        }
        _ => {
            let route = rng.pick(&[Route::Room, Route::Limit]);
            let request = pass(state, 0, 3);
            let result = sweep::as_copy(|| {
                sweep::force(route);
                state.settle_authorized_allocation(&holder(requester), &request, at)
            });
            (
                format!("pass {name} of {requester}, {route:?} forced"),
                result,
            )
        }
    };
    let (gave, applied) = settled_as(&result);
    (format!("{what}: {gave}"), applied)
}

/// Up to three random operations on `state` at `at`; `None` when one
/// failed (the plugin drops such an attempt).
fn random_tally_operations(
    state: &mut ResourceState,
    rng: &mut SplitMix,
    at: SimTime,
    keys: &mut u64,
    log: &mut Vec<String>,
) -> Option<u64> {
    let mut applied = 0;
    for _ in 0..=rng.below(3) {
        let (step, done) = random_tally_operation(state, rng, at, keys);
        let failed = step.contains("error:");
        log.push(format!("  {step}"));
        applied += u64::from(done);
        if failed {
            return None;
        }
    }
    Some(applied)
}

/// One random sequence of `steps` steps from `seed` on the fast path, from
/// `base`: operations, forks (a clone), a save and restore mid-boundary (an
/// encoding decoded, its settlement begun again), an output batch's
/// candidate abandoned or taken in the root's place, a whole-root copy put
/// back, and new boundaries. The tally must equal a read of every
/// reservation, and the running count the split copy's, after every step;
/// every whole-root replacement must drop the tally. From step
/// `missed_note_from`, when given, the first step with an active
/// reservation also runs [`missed_note_then_correcting_write`]. Returns the
/// passes that applied, and whether that shape ran.
#[allow(clippy::too_many_lines)]
fn tally_property(
    base: &ResourceState,
    seed: u64,
    steps: usize,
    missed_note_from: Option<usize>,
) -> (u64, bool) {
    use crate::settle::OperationChecks;
    let mut rng = SplitMix(seed);
    let mut state = base.clone();
    state.begin_boundary_settling(OperationChecks::Limits);
    let mut day = 400_i64;
    let mut keys = 0_u64;
    let mut applied = 0_u64;
    let mut log = vec![format!("seed {seed}")];
    let fail = |log: &[String]| log.join("\n");
    assert_tally(&mut state, &fail(&log));
    let mut missed_note = false;
    let dropped = |state: &ResourceState, log: &[String]| {
        assert!(
            state.undo.tally.is_none(),
            "a whole-root replacement drops the tally: {}",
            log.join("\n")
        );
    };
    for step in 0..steps {
        let at = days(day);
        if missed_note_from.is_some_and(|from| step >= from)
            && !missed_note
            && missed_note_then_correcting_write(&mut state, &mut rng, &log)
        {
            missed_note = true;
            log.push("a missed note, then a write that corrects it".to_owned());
        }
        match rng.below(11) {
            0..=4 => {
                log.push("operations".to_owned());
                let checkpoint = state.clone();
                if let Some(done) =
                    random_tally_operations(&mut state, &mut rng, at, &mut keys, &mut log)
                {
                    applied += done;
                } else {
                    log.push("  failed: the attempt is dropped".to_owned());
                    state = checkpoint;
                }
            }
            5 => {
                log.push("fork".to_owned());
                state = state.clone();
                dropped(&state, &log);
            }
            6 => {
                log.push("save and restore mid-boundary".to_owned());
                let saved = serde_json::to_vec(&state).expect("the root encodes");
                let mut restored: ResourceState =
                    serde_json::from_slice(&saved).expect("the root decodes");
                restored.begin_boundary_settling(OperationChecks::Limits);
                state = restored;
                dropped(&state, &log);
            }
            7 | 8 => {
                let adopt = rng.below(2) == 0;
                log.push(if adopt {
                    "batch taken in the root's place".to_owned()
                } else {
                    "batch abandoned".to_owned()
                });
                let mut candidate = state.detach_candidate();
                match random_tally_operations(&mut candidate, &mut rng, at, &mut keys, &mut log) {
                    Some(done) if adopt => {
                        assert_tally(&mut candidate, &fail(&log));
                        applied += done;
                        state.adopt_candidate(candidate);
                    }
                    Some(_) => {
                        assert_tally(&mut candidate, &fail(&log));
                        state.abandon_candidate(&mut candidate);
                        dropped(&state, &log);
                    }
                    None => {
                        state.abandon_candidate(&mut candidate);
                        dropped(&state, &log);
                        // The plugin counts a tally difference a drop kept
                        // in a failed attempt (review r2, N1 (c)): in this
                        // fault-free test there is none. A count difference
                        // is not counted when the attempt fails, and the
                        // count of a half-written candidate may not encode,
                        // so it is cleared.
                        assert_eq!(
                            state.undo.dropped_tally_mismatch,
                            None,
                            "no tally difference at the failed batch's drop: {}",
                            log.join("\n")
                        );
                        state.undo.dropped_count_mismatch = None;
                    }
                }
            }
            9 => {
                log.push("whole-root copy put back".to_owned());
                state.undo.hold_copy();
                let copy = state.clone();
                let ran = random_tally_operations(&mut state, &mut rng, at, &mut keys, &mut log);
                if ran.is_some() {
                    assert_tally(&mut state, &fail(&log));
                }
                state.restore_whole(copy);
                state.undo.release_copy();
                dropped(&state, &log);
                if ran.is_none() {
                    // As for a failed batch: the plugin counts a kept tally
                    // difference (review r2, N1 (c)), and there is none
                    // here; a count difference of the half-written root is
                    // not counted, and is cleared.
                    assert_eq!(
                        state.undo.dropped_tally_mismatch,
                        None,
                        "no tally difference at the failed put-back's drop: {}",
                        log.join("\n")
                    );
                    state.undo.dropped_count_mismatch = None;
                }
            }
            _ => {
                day += 1;
                log.push(format!("new boundary on day {day}"));
                state.begin_boundary_settling(OperationChecks::Limits);
            }
        }
        assert_tally(&mut state, &fail(&log));
    }
    (applied, missed_note)
}

/// Runs [`tally_property`] for `seeds` of `steps` steps; a third of the
/// seeds on the route a release build takes, and a third with the fault
/// sweep on. With `missed_note`, each seed also runs the missed-note shape
/// once, from a step its seed picks, and some seed must have run it.
/// `CANWU_G145_TALLY_SEED` runs that one seed instead.
fn assert_tally_property(seeds: impl IntoIterator<Item = u64>, steps: usize, missed_note: bool) {
    let (_, base) = lease_reads(SettlePath::Fast);
    let seeds: Vec<u64> = match std::env::var("CANWU_G145_TALLY_SEED") {
        Ok(seed) => vec![seed.parse().expect("CANWU_G145_TALLY_SEED is a u64")],
        Err(_) => seeds.into_iter().collect(),
    };
    let mut applied = 0;
    let mut missed_notes = 0;
    for seed in seeds {
        let from = missed_note.then(|| usize::try_from(seed % 8).expect("step"));
        let run = || tally_property(&base, seed, steps, from);
        let (done, missed) = match seed % 3 {
            0 => with_release_checks(true, run),
            1 => crate::undo::sweep::with_sweep(run),
            _ => run(),
        };
        applied += done;
        missed_notes += u32::from(missed);
    }
    assert!(applied > 0, "some passes applied across the seeds");
    assert!(
        !missed_note || missed_notes > 0,
        "the missed-note shape ran on some seed"
    );
}

/// G-145, CM Design's property test: twelve fixed seeds of 24 steps, each
/// step up to three operations.
#[test]
fn the_reservation_tally_follows_random_operations_forks_saves_batches_and_copies() {
    assert_tally_property((0..12).map(|seed| 145_000 + seed), 24, false);
}

/// CM Design's missed-note shape (fix round 1): six seeds of 24 steps, two
/// on each route, each running [`missed_note_then_correcting_write`] once.
#[test]
fn the_reservation_tally_finds_a_missed_note_at_its_step_and_a_later_write_corrects_it() {
    assert_tally_property((0..6).map(|seed| 145_100 + seed), 24, true);
}

/// The longer variant: 128 seeds of 64 steps.
#[test]
#[ignore = "long: run by hand"]
fn the_reservation_tally_follows_random_operations_forks_saves_batches_and_copies_long() {
    assert_tally_property((0..128).map(|seed| 145_500 + seed), 64, false);
}
