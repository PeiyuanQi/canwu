//! Unit tests of the linear lifecycle settlement (G-142).
//!
//! The differential tests settle the same runs three ways: on the
//! per-operation path of 0.32.0 (a whole validation after every operation,
//! no record moved aside between packets, no requester index), on the path
//! every build takes, and on the fallback forced on valid input (the
//! per-operation path with the index, which a failed fast attempt takes);
//! the first and the last are reachable only through this crate's test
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
}

/// Requires that neither run fell back: each run's own count is zero.
fn assert_never_fell_back(old: &Trace, new: &Trace) {
    for trace in [old, new] {
        assert_eq!(
            trace.fallback_count, 0,
            "valid input never falls back: {:?}",
            trace.fallbacks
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
    /// Requester index reads, in the scenario's boundary that settles the
    /// day-2 cancels and the pass behind them, for a requester a demand of
    /// which left the index earlier in that boundary; not compared between
    /// paths (the old path keeps no index, the forced fallback moves
    /// nothing aside).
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
