//! G-140, the resource archive horizon (design revision 8, §11): the
//! resource tests (R) 1-10, 12, 13, 17, 21, 22, 27-30.
//!
//! Every run uses `CompactedCanwu` unless a test says otherwise, each copy
//! with its own store. "Carried" means the test saw the record behind a cut
//! and a horizon commit's `carried` list it. The horizon `H` is 180 days and
//! a month 30 days, so a line drawn at the start of a month falls on whole
//! months.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::needless_pass_by_value
)]

#[allow(dead_code, clippy::missing_panics_doc, clippy::must_use_candidate)]
mod support_g140;

use canwu_api::{
    ArchiveSweepFloorV1, ArchivedRecordV1, CommandAttemptOutcome, CompactedCanwu, DomainRecordRef,
    DomainRecordVersionRef, DomainRecordVersionSource, ErrorCode, EvidenceRef,
    PluginIngressRequest, SimDuration, SimTime,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use support_g140::*;

/// `H`, in days.
const H_DAYS: i64 = 180;
/// A month, in days.
const MONTH_DAYS: i64 = 30;
/// One MiB, the smallest step byte limit.
const ONE_MIB: u64 = 1 << 20;
/// Two MiB.
const TWO_MIB: u64 = 2 << 20;

fn h() -> SimDuration {
    SimDuration::days(H_DAYS)
}

/// A compacted run with the opt-in and its own store.
fn opted(seed: u64) -> Fx<CompactedCanwu> {
    let store = Store::default();
    Fx::new(compact_run(seed, world(limits(Some(h()))), &store), store)
}

/// A compacted run without the opt-in.
fn plain(seed: u64) -> Fx<CompactedCanwu> {
    let store = Store::default();
    Fx::new(compact_run(seed, world(limits(None)), &store), store)
}

/// A full-history run with the opt-in.
fn opted_full(seed: u64) -> Fx<canwu_api::Canwu> {
    let store = Store::default();
    Fx::new(full_run(seed, world(limits(Some(h()))), &store), store)
}

/// A copy of `fx` that continues on its own store: a fork with a deep copy
/// of the store attached.
fn copy_of(fx: &Fx<CompactedCanwu>) -> Fx<CompactedCanwu> {
    let store = fx.store.deep_copy();
    let mut run = fx.run.fork_run();
    run.attach(&store);
    let mut copy = Fx::new(run, store);
    copy.requests = fx.requests;
    copy.control = fx.control.clone();
    copy.pending_drops = fx.pending_drops.clone();
    copy.budget = fx.budget;
    copy.candidate_limit = fx.candidate_limit;
    copy
}

/// One filler operation and the commits that archive it, at `at`.
fn filler<H: Host>(fx: &mut Fx<H>, at: SimTime) {
    fx.settle_at(at);
    let name = format!("filler:{}", at.as_minutes());
    fx.allocate(&name);
    fx.commit_all();
}

/// Archives `names`, one allocation pass each, at day 1. The first commit
/// is explicit: `commit_all` leaves a lone candidate, which it takes for
/// the last commit's receipt, so a single name would stay hot.
fn archive_early<H: Host>(fx: &mut Fx<H>, names: &[&str]) {
    fx.settle_at(days(1));
    for name in names {
        fx.allocate(name);
    }
    fx.commit();
    fx.commit_all();
}

/// The first, no-move advance: its line is the first commit at day H + 10.
fn first_line<H: Host>(fx: &mut Fx<H>) {
    filler(fx, days(H_DAYS + 10));
    let steps = fx.advance(None);
    assert!(!steps.is_empty(), "a line can be drawn");
    let horizon = fx.horizon().expect("horizon");
    assert_eq!(horizon.cut_revision(), 1, "the first advance cuts nothing");
    assert!(horizon.line_revision() > 1);
    fx.prune_all();
    filler(fx, days(H_DAYS + 40));
}

/// The first moving advance: its cut is the first line, so every record
/// archived before day H + 10 leaves the window.
fn first_cut<H: Host>(fx: &mut Fx<H>) -> Vec<Step> {
    fx.settle_at(days(2 * H_DAYS + 20));
    let line = fx.horizon().expect("horizon").line_revision();
    let steps = fx.advance(None);
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), line);
    fx.prune_all();
    steps
}

/// Archives `names` at day 1 and moves the cut past them.
fn behind_the_cut<H: Host>(fx: &mut Fx<H>, names: &[&str]) {
    archive_early(fx, names);
    first_line(fx);
    first_cut(fx);
}

fn is_filtered<T>(answer: &ResourceArchivedRecordV1<T>) -> bool {
    matches!(
        answer,
        ArchivedRecordV1::BehindHorizon(ResourceArchiveBehindHorizonV1::Filtered { .. })
    )
}

fn is_not_in_window<T>(answer: &ResourceArchivedRecordV1<T>) -> bool {
    matches!(
        answer,
        ArchivedRecordV1::BehindHorizon(ResourceArchiveBehindHorizonV1::NotInWindow { .. })
    )
}

fn pin(record: &ResourceTerminalRecordKeyV1, label: &str) -> (String, String) {
    (pin_of(record), label.to_owned())
}

// ---------------------------------------------------------------------------
// Test 2
// ---------------------------------------------------------------------------

/// Test 2 (the parts this fixture reaches). Proves that an `Outcome` key
/// behind the cut, answered `Filtered` from the filter, still refuses
/// another request: at command admission with `IdempotencyConflict`, and at
/// settlement of an ingress that skips command admission with an
/// `OperationKeyTaken` skip, leaving the root unchanged. A build whose
/// filter lost the key, or whose answer for it is `Absent`/`NotInWindow`,
/// admits the second request and settles a second outcome, so it fails.
#[test]
fn a_duplicate_behind_the_horizon_is_refused() {
    let mut fx = opted(1402);
    behind_the_cut(&mut fx, &["dup:a"]);
    let taken = key("dup:a");
    assert!(is_filtered(&fx.outcome_answer(&taken)));
    assert!(!fx.state().outcomes.contains_key(&taken));

    // Command admission.
    let before = fx.state();
    let request = ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
        operation_key: taken.clone(),
        expected_state_revision: before.state_revision,
        at: fx.now(),
        candidate_limit: 2,
    });
    let CommandAttemptOutcome::Rejected { error } = fx.resource_command(request) else {
        panic!("a reused archived key was admitted");
    };
    assert_eq!(
        error.code,
        ErrorCode::IdempotencyConflict,
        "{}",
        error.message
    );
    assert_eq!(fx.state(), before);

    // An ingress that skips command admission.
    let events = fx.run.all_events().len();
    let mut other = fx.allocation("dup:a");
    other.candidate_limit = 2;
    fx.enqueue_allocation(&other);
    fx.settle();
    let skipped = skips(&fx.run.all_events()[events..]);
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(
        skipped[0].reason,
        ResourceIngressSkipReasonV1::OperationKeyTaken
    );
    assert_eq!(skipped[0].operation_key.as_ref(), Some(&taken));
    assert!(!fx.state().outcomes.contains_key(&taken));
    assert_eq!(fx.state().outcomes, before.outcomes);
}

/// A compacted run with the opt-in, the evidence records `ids` and its own
/// store.
fn opted_with_evidence(seed: u64, ids: &[&str]) -> Fx<CompactedCanwu> {
    let store = Store::default();
    Fx::new(
        evidence_run(seed, world(limits(Some(h()))), &store, ids),
        store,
    )
}

/// A loss of one unit of the source account under `operation_key`.
fn loss_request(
    operation_key: &ResourceOperationKey,
    loss_id: &str,
    revision: ResourceRevision,
    cause: &str,
    at: SimTime,
    completion_certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::RecordLoss(ResourceAccountLossRequestV1 {
        operation_key: operation_key.clone(),
        loss_id: ResourceLossId::new(loss_id).expect("loss"),
        account: account("source"),
        expected_account_revision: revision,
        quantity: 1,
        cause: EvidenceRef::DomainRecordVersion(evidence(cause)),
        allow_protected: false,
        at,
        completion_certificate,
    })
}

/// Test 2, the reused loss identity. Proves that a loss whose identity is
/// behind the cut, answered `Filtered` from the filter, still takes its
/// identity: a later loss under a new operation key and the same identity
/// is refused at settlement with `idempotency_conflict`, and nothing is
/// lost. A control under a fresh identity, with the same spent
/// certificate, is refused for another reason, so the conflict comes from
/// the identity alone. A build that answers a filtered loss identity as
/// free refuses the reuse for the certificate instead (any code but
/// `idempotency_conflict`), so the test fails.
#[test]
fn a_duplicate_behind_the_horizon_is_refused_for_a_loss_identity() {
    let mut fx = opted_with_evidence(1442, &["loss:a"]);
    fx.settle_at(days(1));
    let at = fx.now();
    let source = account("source");
    let revision = fx.state().accounts[&source].revision;
    let first = key("fixture:loss-op:first");
    let lease = lease_of(
        "loss",
        first.clone(),
        &[
            CompletionLockedTargetV1::Account {
                id: source.clone(),
                revision,
            },
            CompletionLockedTargetV1::ExternalRecord {
                version: evidence("loss:a"),
            },
        ],
        at,
        Vec::new(),
        Some(CompletionOperationBindingV1::new(
            ResourceOperationKind::Loss,
            1,
        )),
        next_boundary(&fx.run),
    );
    let certificate = activate(&mut fx, "loss", &lease);
    let admitted = fx.resource_command(loss_request(
        &first,
        "fixture:loss:a",
        revision,
        "loss:a",
        at,
        certificate.clone(),
    ));
    assert!(
        matches!(admitted, CommandAttemptOutcome::Accepted { .. }),
        "{admitted:?}"
    );
    let loss_id = ResourceLossId::new("fixture:loss:a").expect("loss");
    let recorded = fx.state();
    assert_eq!(
        recorded.outcomes[&first].status,
        ResourceOperationStatus::Applied,
        "{:?}",
        recorded.outcomes[&first].rejection_reason
    );
    assert!(recorded.losses.contains_key(&loss_id));

    fx.commit_all();
    first_line(&mut fx);
    first_cut(&mut fx);
    let answer = fx.record_answer(&ResourceTerminalRecordKeyV1::Loss(loss_id.clone()));
    assert!(is_filtered(&answer), "{answer:?}");
    let before = fx.state();
    assert!(!before.losses.contains_key(&loss_id));
    let revision = before.accounts[&source].revision;

    for (name, identity, conflict) in [
        ("fresh", "fixture:loss:fresh", false),
        ("reuse", "fixture:loss:a", true),
    ] {
        let operation_key = key(&format!("fixture:loss-op:{name}"));
        let at = fx.now();
        let admitted = fx.resource_command(loss_request(
            &operation_key,
            identity,
            revision,
            "loss:a",
            at,
            certificate.clone(),
        ));
        assert!(
            matches!(admitted, CommandAttemptOutcome::Accepted { .. }),
            "{name}: {admitted:?}"
        );
        let outcome = fx.state().outcomes[&operation_key].clone();
        assert_eq!(outcome.status, ResourceOperationStatus::Rejected, "{name}");
        assert_eq!(
            outcome.rejection_code.as_deref() == Some("idempotency_conflict"),
            conflict,
            "{name}: {outcome:?}"
        );
    }
    let after = fx.state();
    assert_eq!(after.losses, before.losses);
    assert_eq!(
        after.accounts[&source].balance,
        before.accounts[&source].balance
    );
}

/// A credit of one unit to the source account under `operation_key`, from
/// a production record that does not exist.
fn production_credit(
    operation_key: &str,
    source: &DomainRecordVersionRef,
) -> ResourceCreditRequestV1 {
    ResourceCreditRequestV1 {
        operation_key: key(operation_key),
        account: account("source"),
        expected_account_revision: ResourceRevision::INITIAL,
        resource_revision: resource_revision(),
        unit_revision: unit(),
        quantity: 1,
        source: ResourceCreditSourceV1::Production(source.clone()),
        at: SimTime::EPOCH,
        completion_certificate: CompletionLeaseActivationCertificateV1 {
            acquisition: CompletionLeaseAcquisitionId::new("fixture:lease:output")
                .expect("acquisition"),
            acquisition_revision: ResourceRevision::INITIAL,
            operation_key: key(operation_key),
            prepared_grants: Vec::new(),
            locked_target_versions: Vec::new(),
            recipe_digest: "2".repeat(64),
            eligibility_time: SimTime::EPOCH,
            eligibility_envelope_digest: "3".repeat(64),
            activation_boundary: 1,
            semantic_digest: "4".repeat(64),
        },
    }
}

/// Test 2, the credit batch. Proves that a production output batch whose
/// second credit reuses an `Outcome` key behind the cut is refused whole:
/// one `OperationKeyTaken` skip naming that key, no outcome for the first,
/// fresh credit, and the root unchanged. The batch's key check runs before
/// its provider checks, so the batch needs no production run. A build that
/// answers the filtered key as free goes on to the provider checks and
/// skips the batch for them (`FailedSettlementChecks`), so the test fails.
#[test]
fn a_duplicate_behind_the_horizon_is_refused_in_a_credit_batch() {
    let mut fx = opted(1443);
    behind_the_cut(&mut fx, &["batch:taken"]);
    let taken = key("batch:taken");
    assert!(is_filtered(&fx.outcome_answer(&taken)));
    let source = DomainRecordVersionRef {
        record: DomainRecordRef::new("canwu.production", "runtime", "fixture"),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    };
    let batch = ResourceProductionOutputBatchV1 {
        provider_plugin: "canwu-production".to_owned(),
        provider_source: source.clone(),
        requests: vec![
            production_credit("batch:fresh", &source),
            production_credit("batch:taken", &source),
        ],
    };
    let before = fx.state();
    let events = fx.run.all_events().len();
    let at = fx.now();
    fx.run
        .enqueue_plugin_ingress(PluginIngressRequest::new(
            PLUGIN_NAME,
            RESOURCE_PRODUCTION_OUTPUT_BATCH_INGRESS,
            at,
            serde_json::to_value(&batch).expect("batch payload"),
        ))
        .expect("the batch queues");
    fx.settle();
    let skipped = skips(&fx.run.all_events()[events..]);
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(
        skipped[0].reason,
        ResourceIngressSkipReasonV1::OperationKeyTaken
    );
    assert_eq!(skipped[0].operation_key.as_ref(), Some(&taken));
    let after = fx.state();
    assert!(!after.outcomes.contains_key(&key("batch:fresh")));
    assert_eq!(after, before, "a refused batch leaves the root unchanged");
}

// ---------------------------------------------------------------------------
// Test 3
// ---------------------------------------------------------------------------

fn lease_request(suffix: &str, at: SimTime) -> RequestCompletionLeaseV1 {
    RequestCompletionLeaseV1 {
        id: acquisition(suffix),
        operation_key: key(&format!("fixture:operation:{suffix}")),
        holder: holder(CUSTODIAN),
        operation_namespace: NAMESPACE.to_owned(),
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
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 2,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
        policy_class: CompletionPolicyClassV1::Guaranteed,
    }
}

/// Settles a single-step lease of the custodian on the source account at
/// `revision` through the completion ingress.
fn single_step(fx: &mut Fx<CompactedCanwu>, suffix: &str, revision: ResourceRevision) {
    let at = fx.now();
    let targets = [CompletionLockedTargetV1::Account {
        id: account("source"),
        revision,
    }];
    let operation = ResourceCompletionOperationV1::SingleStepLease(SingleStepCompletionLeaseV1 {
        lease: lease_request(suffix, at),
        grant_id: CompletionCapacityGrantId::new(format!("fixture:grant:{suffix}")).expect("grant"),
        target_versions: targets.to_vec(),
        current_boundary: next_boundary(&fx.run),
    });
    enqueue_resource_completion_operation(&mut fx.run, at, &operation).expect("completion ingress");
    fx.settle();
}

/// The recorded outcome of the custodian's tracked `Acquire` of `suffix`.
fn acquire(fx: &mut Fx<CompactedCanwu>, suffix: &str) -> ResourceOperationOutcome {
    let request = ResourceOperationRequestV1::Completion(ResourceCompletionOperationV1::Acquire(
        lease_request(suffix, fx.now()),
    ));
    let operation_key = request.operation_key();
    let admitted = fx.resource_command(request);
    assert!(
        matches!(admitted, CommandAttemptOutcome::Accepted { .. }),
        "{admitted:?}"
    );
    fx.state().outcomes[&operation_key].clone()
}

/// Both siblings of test 3 behind the cut: a rejected single step under
/// `rejected` and an applied one under `applied`.
fn siblings_behind_the_cut() -> Fx<CompactedCanwu> {
    let mut fx = opted(1403);
    fx.settle_at(days(1));
    let revision = fx.state().accounts[&account("source")].revision;
    let stale = revision.next().expect("revision");
    single_step(&mut fx, "rejected", stale);
    single_step(&mut fx, "applied", revision);
    let lease_key =
        |suffix: &str| key(&format!("resource:completion:lease:fixture:lease:{suffix}"));
    let state = fx.state();
    assert_eq!(
        state.outcomes[&lease_key("rejected")].status,
        ResourceOperationStatus::Rejected
    );
    assert_eq!(
        state.outcomes[&lease_key("applied")].status,
        ResourceOperationStatus::Applied
    );
    fx.commit_all();
    first_line(&mut fx);
    first_cut(&mut fx);
    for (suffix, applied) in [("rejected", false), ("applied", true)] {
        match fx.outcome_answer(&lease_key(suffix)) {
            ArchivedRecordV1::BehindHorizon(ResourceArchiveBehindHorizonV1::Filtered {
                applied: kept,
                ..
            }) => assert_eq!(kept, applied, "{suffix}"),
            other => panic!("the {suffix} sibling is not behind the cut: {other:?}"),
        }
    }
    fx
}

/// Test 3. Proves that a lease start whose sibling (the single step of the
/// same acquisition identity) was rejected, and is now behind the cut, is
/// not refused for its identity: the filter keeps the sibling's applied
/// flag `false`. A build that refuses on any filter hit, ignoring the flag,
/// records `idempotency_conflict` here, so it fails.
#[test]
fn a_sibling_rejected_lease_start_behind_the_horizon_is_still_admitted() {
    let mut fx = siblings_behind_the_cut();
    let outcome = acquire(&mut fx, "rejected");
    assert_eq!(
        (outcome.status, outcome.rejection_code.as_deref()),
        (ResourceOperationStatus::Applied, None),
        "the lease start is admitted and applies: {outcome:?}"
    );
}

/// Test 3's pair. Proves that a lease start whose applied sibling is behind
/// the cut is still refused with `idempotency_conflict`, from the filter's
/// applied flag. A build that answers a filtered sibling as absent starts a
/// second lease of the identity, so it fails.
#[test]
fn an_applied_sibling_lease_start_behind_the_horizon_is_still_refused() {
    let mut fx = siblings_behind_the_cut();
    let before = fx.state().completion_leases;
    let outcome = acquire(&mut fx, "applied");
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
    assert_eq!(
        outcome.rejection_code.as_deref(),
        Some("idempotency_conflict")
    );
    assert_eq!(fx.state().completion_leases, before);
}

// ---------------------------------------------------------------------------
// Test 4
// ---------------------------------------------------------------------------

/// Test 4 (plain operation). Proves that the exact same request re-sent
/// after its outcome went behind the cut settles nothing: the filter keeps
/// the first 64 bits of its request digest, so the resend is recognised as
/// its own; no second outcome, the root unchanged (state revision and every
/// field), and no event at all (a same-request resend leaves no skip). A
/// build that compares digests wrongly records an `OperationKeyTaken` skip
/// or settles a second outcome, so it fails.
#[test]
fn a_same_request_resend_behind_the_horizon_stays_a_no_op() {
    let mut fx = opted(1404);
    fx.settle_at(days(1));
    let first = fx.allocate("resend:a");
    // A lone name: commit it explicitly (see `archive_early`).
    fx.commit();
    fx.commit_all();
    first_line(&mut fx);
    first_cut(&mut fx);
    assert!(is_filtered(&fx.outcome_answer(&first.operation_key)));

    let before = fx.state();
    let events = fx.run.all_events().len();
    fx.enqueue_allocation(&first);
    fx.settle();
    let after = fx.state();
    assert_eq!(after.state_revision, before.state_revision);
    assert_eq!(after, before, "the resend changed the root");
    assert!(!after.outcomes.contains_key(&first.operation_key));
    let new_events = &fx.run.all_events()[events..];
    assert!(skips(new_events).is_empty(), "{:?}", skips(new_events));
    assert!(
        new_events.is_empty(),
        "a resend leaves no event: {new_events:?}"
    );
}

/// Test 4, a G-125 batch member. Proves that a batch lease's member, sent
/// again with the exact request that settled once its outcome is behind
/// the cut, is admitted as the resend it is and settles nothing: no second
/// outcome, the root unchanged (state revision and every field), and no
/// resource event, settlement or skip. The member's outcome is found
/// through the filter's request digest, before the spent lease is looked
/// at. A build that loses the digest refuses the member as a reused key or
/// for its spent lease, so the test fails.
#[test]
fn a_same_request_resend_of_a_batch_member_behind_the_horizon_stays_a_no_op() {
    let names = ["g125:a", "g125:b"];
    let mut fx = opted_with_evidence(1444, &names);
    fx.settle_at(days(1));
    let at = fx.now();
    let source = account("source");
    let found = fx.state().accounts[&source].revision;
    let to = CompletionLockedTargetV1::Account {
        id: source.clone(),
        revision: found,
    };
    let members: Vec<CompletionBatchMemberV1> = names
        .iter()
        .map(|name| {
            CompletionBatchMemberV1::new(
                key(&format!("fixture:inflow:{name}")),
                CompletionOperationBindingV1::new(ResourceOperationKind::Credit, 5),
                vec![
                    to.clone(),
                    CompletionLockedTargetV1::ExternalRecord {
                        version: evidence(name),
                    },
                ],
            )
        })
        .collect();
    let targets: Vec<CompletionLockedTargetV1> = members
        .iter()
        .flat_map(|member| member.targets.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let lease = lease_of(
        "batch",
        key("fixture:lease-for:batch"),
        &targets,
        at,
        members,
        None,
        next_boundary(&fx.run),
    );
    let certificate = activate(&mut fx, "batch", &lease);
    let requests: Vec<ResourceOperationRequestV1> = names
        .iter()
        .map(|name| {
            ResourceOperationRequestV1::Credit(ResourceCreditRequestV1 {
                operation_key: key(&format!("fixture:inflow:{name}")),
                account: source.clone(),
                expected_account_revision: found,
                resource_revision: resource_revision(),
                unit_revision: unit(),
                quantity: 5,
                source: ResourceCreditSourceV1::ExternalInflow(evidence(name)),
                at,
                completion_certificate: certificate.clone(),
            })
        })
        .collect();
    for request in &requests {
        let admitted = fx.resource_command(request.clone());
        assert!(
            matches!(admitted, CommandAttemptOutcome::Accepted { .. }),
            "{admitted:?}"
        );
        let outcome = &fx.state().outcomes[&request.operation_key()];
        assert_eq!(
            outcome.status,
            ResourceOperationStatus::Applied,
            "{:?}",
            outcome.rejection_reason
        );
    }

    fx.commit_all();
    first_line(&mut fx);
    first_cut(&mut fx);
    let member = &requests[0];
    let member_key = member.operation_key();
    assert!(is_filtered(&fx.outcome_answer(&member_key)));

    let before = fx.state();
    let events = fx.run.all_events().len();
    let admitted = fx.resource_command(member.clone());
    assert!(
        matches!(admitted, CommandAttemptOutcome::Accepted { .. }),
        "a resend of the settled request is admitted: {admitted:?}"
    );
    let after = fx.state();
    assert_eq!(after.state_revision, before.state_revision);
    assert_eq!(after, before, "the resend changed the root");
    assert!(!after.outcomes.contains_key(&member_key));
    let new_events = &fx.run.all_events()[events..];
    assert!(skips(new_events).is_empty(), "{:?}", skips(new_events));
    let resource_events: Vec<_> = new_events
        .iter()
        .filter(|event| {
            event
                .kind
                .plugin_identity()
                .is_some_and(|(plugin, _)| plugin == PLUGIN_NAME)
        })
        .collect();
    assert!(resource_events.is_empty(), "{resource_events:?}");
}

// ---------------------------------------------------------------------------
// Test 5
// ---------------------------------------------------------------------------

/// Answers a run gives for `keys`: whether each is found, filtered, not in
/// the window, or absent.
fn answers(
    state: &ResourceState,
    store: &Store,
    keys: &[ResourceTerminalRecordKeyV1],
) -> Vec<String> {
    keys.iter()
        .map(|record| {
            match archived_resource_terminal_record(state, store, record).expect("lookup") {
                ArchivedRecordV1::Found(found) => format!("found:{:?}", found.key),
                ArchivedRecordV1::BehindHorizon(behind) => format!("behind:{behind:?}"),
                ArchivedRecordV1::Absent => "absent".to_owned(),
            }
        })
        .collect()
}

fn code_of(result: Result<(), canwu_api::CanwuError>) -> Option<ErrorCode> {
    result.err().map(|error| error.code)
}

/// Test 5. Proves the save/sweep contract of §7 and step A:
/// - the latest save passes `check_resource_archive_restore` before and
///   after the sweep, and restores to the same state hash, checkpoint hash
///   and answers (every pinned key, a sample of filter keys);
/// - after the live run applies another horizon, the sweep's floor is the
///   lower of the save's and the live run's, and the save still passes;
/// - last month's save fails with `ArchiveBehindHorizon` after this month's
///   sweep, and so does an earlier autosave with the same cut whose lookup
///   root was swept;
/// - a save that never cut passes against floor 1.
///
/// A sweep that deletes what the save reads, or a floor taken from the live
/// run alone, fails the first two; a restore check that ignores the floor
/// or the lookup root passes the stale saves, so it fails.
#[test]
fn a_restore_after_a_sweep_equals_one_before_it() {
    let mut fx = opted(1405);
    archive_early(&mut fx, &["kept:a", "kept:b", "kept:c"]);
    let pinned = outcome_key("kept:a");
    fx.set_pins(&[pin(&pinned, "project")]);
    first_line(&mut fx);
    let last_month = fx.save();
    first_cut(&mut fx);
    let sample = vec![
        pinned.clone(),
        outcome_key("kept:b"),
        outcome_key("kept:c"),
        outcome_key(&format!("filler:{}", days(H_DAYS + 10).as_minutes())),
    ];
    assert!(is_filtered(&fx.record_answer(&outcome_key("kept:b"))));
    assert!(matches!(
        fx.record_answer(&pinned),
        ArchivedRecordV1::Found(_)
    ));

    // An autosave with this cut, then more commits and the month-end save.
    let autosave = fx.save();
    filler(&mut fx, days(2 * H_DAYS + 25));
    filler(&mut fx, days(2 * H_DAYS + 26));
    let latest = fx.save();
    assert_eq!(
        latest
            .state
            .archive_horizon
            .as_ref()
            .map(ResourceArchiveHorizonStateV1::cut_revision),
        autosave
            .state
            .archive_horizon
            .as_ref()
            .map(ResourceArchiveHorizonStateV1::cut_revision),
    );

    let restore_view = |store: &Store| {
        let run = latest.restore(store).expect("the latest save restores");
        check_resource_archive_restore(&run, store, &store.floor())
            .expect("the latest save passes the restore check");
        (
            run.state_hash(),
            run.checkpoint_hash().to_owned(),
            answers(&state(&run), store, &sample),
        )
    };
    let before_sweep = restore_view(&fx.store);

    // The live run applies another horizon after the save.
    filler(&mut fx, days(3 * H_DAYS + 30));
    let live_steps = fx.advance(None);
    assert!(!live_steps.is_empty());
    fx.prune_all();
    let live_floor = resource_archive_sweep_floor(&fx.run).expect("live floor");
    let sweep_floor = ArchiveSweepFloorV1::lowest([&latest.floor, &live_floor]);
    assert_eq!(
        sweep_floor.base(RESOURCE_ARCHIVE_FLOOR_KEY),
        latest
            .floor
            .base(RESOURCE_ARCHIVE_FLOOR_KEY)
            .min(live_floor.base(RESOURCE_ARCHIVE_FLOOR_KEY)),
    );
    assert!(
        live_floor.base(RESOURCE_ARCHIVE_FLOOR_KEY)
            >= latest.floor.base(RESOURCE_ARCHIVE_FLOOR_KEY)
    );
    // No F372 drops here: the pages the live run's later commits superseded
    // include the latest save's head, and dropping them gives that save up
    // (`PreparedResourceArchiveBatchV1::superseded_lookup_pages`). The sweep
    // over the save's and the live run's manifests removes what neither
    // reads.
    fx.sweep(&latest);
    let after_sweep = restore_view(&fx.store);
    assert_eq!(before_sweep, after_sweep);

    // Last month's save, before the first cut, is behind the store floor.
    let stale = last_month
        .restore(&fx.store)
        .expect("the checkpoint itself restores");
    assert_eq!(
        code_of(check_resource_archive_restore(
            &stale,
            &fx.store,
            &fx.store.floor()
        )),
        Some(ErrorCode::ArchiveBehindHorizon)
    );
    // The autosave shares the cut, but its lookup root was swept.
    let root = autosave
        .state
        .archive_head
        .directory_root
        .clone()
        .expect("head");
    assert_ne!(Some(root), latest.state.archive_head.directory_root);
    let older = autosave
        .restore(&fx.store)
        .expect("the checkpoint itself restores");
    assert_eq!(
        code_of(check_resource_archive_restore(
            &older,
            &fx.store,
            &fx.store.floor()
        )),
        Some(ErrorCode::ArchiveBehindHorizon)
    );

    // A run that never cut passes against floor 1.
    let mut never = opted(1415);
    archive_early(&mut never, &["never:a"]);
    let save = never.save();
    let restored = save.restore(&never.store).expect("restores");
    check_resource_archive_restore(&restored, &never.store, &ArchiveSweepFloorV1::default())
        .expect("a save that never cut passes floor 1");
}

// ---------------------------------------------------------------------------
// Tests 6-8 and 22
// ---------------------------------------------------------------------------

/// Archives `x` early and draws the first line, so that the next advance
/// cuts past `x`; returns the fixture just before that advance opens.
fn before_the_cutting_advance(seed: u64, names: &[&str]) -> Fx<CompactedCanwu> {
    let mut fx = opted(seed);
    archive_early(&mut fx, names);
    first_line(&mut fx);
    fx.settle_at(days(2 * H_DAYS + 20));
    fx
}

/// Test 6, `PinNotCarried`. Proves the closing commit's pin check (B7)
/// through public paths: the step is prepared with no pin, then a holder
/// command admitted at the start of the applying boundary pins a record
/// behind the target cut, without any admission check. The close sees it
/// in phase 7 and is stale with `PinNotCarried` naming the key and holder;
/// re-prepared, the next step carries it, the advance closes, and its
/// `Committed` receipt counts 0 dangling pins. A build that checks pins only
/// at prepare applies the first close and leaves the pin dangling behind
/// the cut, so it fails.
#[test]
fn a_horizon_close_missing_a_pin_is_stale() {
    let x = outcome_key("late:x");
    let mut fx = before_the_cutting_advance(1406, &["late:x"]);
    let prepared = fx.prepare_step(true, None).expect("an advance opens");
    let horizon = prepared.horizon.clone().expect("a horizon step");
    assert!(horizon.closes, "the default budget closes in one step");
    assert!(prepared.carried.is_empty());
    let cut_before = fx.horizon().expect("horizon").cut_revision();
    let late = pin(&x, "late");
    let step = fx.apply_step_with(prepared, |fx| {
        let mut pins = fx.held_pins();
        pins.push(late.clone());
        fx.control["pins"] = serde_json::json!(
            pins.iter()
                .map(|(key, label)| serde_json::json!([key, label]))
                .collect::<Vec<_>>()
        );
        fx.enqueue_control();
    });
    assert_eq!(
        step.receipt.disposition,
        ResourceArchiveMaintenanceDispositionV1::RejectedStale
    );
    assert_eq!(
        step.receipt.horizon_refusal,
        Some(ResourceArchiveHorizonRefusalV1::PinNotCarried {
            key: late.0.clone(),
            holder: canwu_api::ArchivePinHolder {
                plugin: HOLDER_PLUGIN_NAME.to_owned(),
                holder: "late".to_owned(),
            },
        })
    );
    assert_eq!(step.receipt.dangling_pins, None, "N16");
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), cut_before);

    let steps = fx.advance(None);
    let carried: Vec<_> = steps
        .iter()
        .flat_map(|step| step.prepared.carried.clone())
        .collect();
    assert!(carried.contains(&x), "{carried:?}");
    let close = steps.last().expect("a closing step");
    assert!(close.closes());
    assert_eq!(close.receipt.dangling_pins, Some(0));
    assert!(fx.horizon().expect("horizon").cut_revision() > cut_before);
    assert!(matches!(fx.record_answer(&x), ArchivedRecordV1::Found(_)));
}

/// Test 6, `PinsUnavailable`. Proves that a pin handler that fails only at
/// apply (it reads its own record, which a holder command changes without
/// moving the resource root) makes the closing commit stale with
/// `PinsUnavailable` naming the plugin, and that the close applies once the
/// handler works. A build that treats a failed handler as no pins applies a
/// close that may leave a pinned record behind the cut, so it fails.
#[test]
fn a_horizon_close_whose_pins_fail_at_apply_is_stale() {
    let mut fx = before_the_cutting_advance(1416, &["fail:x"]);
    let prepared = fx.prepare_step(true, None).expect("an advance opens");
    let root_before = fx.state().archive_head.clone();
    let step = fx.apply_step_with(prepared, |fx| {
        fx.control["fail"] = serde_json::json!(true);
        fx.enqueue_control();
    });
    assert_eq!(
        step.receipt.disposition,
        ResourceArchiveMaintenanceDispositionV1::RejectedStale
    );
    let Some(ResourceArchiveHorizonRefusalV1::PinsUnavailable { plugin, .. }) =
        step.receipt.horizon_refusal.clone()
    else {
        panic!("{:?}", step.receipt.horizon_refusal);
    };
    assert_eq!(plugin, HOLDER_PLUGIN_NAME);
    assert_eq!(fx.state().archive_head, root_before);
    fx.set_handler_fails(false);
    let steps = fx.advance(None);
    assert!(steps.last().is_some_and(Step::closes));
}

/// Test 7. Proves that a holding first made in phase 7 of the boundary that
/// draws a new line (checked with `resource_archive_pin_admissible_in_view`
/// against the cut it reads) is carried by the next advance, whose cut is
/// that line. A build that drops pins admitted in the line's boundary from
/// the carry leaves the record behind the cut, so the record is not
/// `Found` and the test fails.
#[test]
fn a_pin_made_in_the_line_boundary_is_carried_by_the_next_advance() {
    let mut fx = opted(1407);
    let x = outcome_key("line:x");
    archive_early(&mut fx, &["line:x"]);
    filler(&mut fx, days(H_DAYS + 10));
    // The line's boundary: the opening step applies in a daily boundary in
    // which the holder's phase-7 system holds the record.
    let now = fx.now();
    fx.request_holding("line", std::slice::from_ref(&x), "project", now);
    let prepared = fx.prepare_step(true, None).expect("an advance opens");
    let line = prepared
        .horizon
        .as_ref()
        .and_then(|horizon| horizon.open.as_ref())
        .expect("an opening step")
        .line_revision;
    let ingress = enqueue_resource_archive(&mut fx.run, &prepared, &fx.store).expect("enqueue");
    let events = fx.run.all_events().len();
    fx.settle_daily_at(now);
    assert_eq!(
        holding_events(&fx.run.all_events()[events..]),
        vec![("line".to_owned(), true)]
    );
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &ingress).expect("finalize");
    fx.settle();
    assert_eq!(fx.horizon().expect("horizon").line_revision(), line);
    assert!(fx.run.pins().pins.contains_key(&pin_of(&x)));
    fx.prune_all();
    filler(&mut fx, days(H_DAYS + 40));
    let steps = first_cut(&mut fx);
    assert!(
        steps.iter().any(|step| step.prepared.carried.contains(&x)),
        "the next advance carries the held record"
    );
    assert!(matches!(fx.record_answer(&x), ArchivedRecordV1::Found(_)));
}

/// Test 8. Proves that once a line is drawn past an archived record, a new
/// holding of it is refused by the admission check, as the holding's own
/// recorded refusal, and pins nothing. A build whose check ignores the line
/// admits it, so the test fails.
#[test]
fn admission_refuses_a_new_pin_behind_the_line() {
    let mut fx = opted(1408);
    let x = outcome_key("behind:x");
    archive_early(&mut fx, &["behind:x"]);
    first_line(&mut fx);
    assert!(
        !resource_archive_pin_admissible(&fx.state(), &fx.store, &x).expect("host check"),
        "the host check agrees"
    );
    let at = fx.now() + SimDuration::days(1);
    fx.request_holding("behind", std::slice::from_ref(&x), "project", at);
    let events = fx.run.all_events().len();
    fx.settle_daily_at(at);
    assert_eq!(
        holding_events(&fx.run.all_events()[events..]),
        vec![("behind".to_owned(), false)]
    );
    assert!(!fx.run.pins().pins.contains_key(&pin_of(&x)));
}

/// Test 22. Proves that a holding a host-side check admitted can still be
/// refused when it settles: the host's check passes, two horizon commits
/// that move the line apply before the holding's due boundary, and the
/// phase-7 check then refuses it. A build that trusts the host check pins a
/// record behind the line, so the test fails.
#[test]
fn a_holding_admitted_two_commits_stale_is_refused_at_settlement() {
    let mut fx = opted(1422);
    let x = outcome_key("stale:x");
    archive_early(&mut fx, &["stale:x"]);
    assert!(resource_archive_pin_admissible(&fx.state(), &fx.store, &x).expect("host check"));
    let due = days(3 * H_DAYS);
    fx.request_holding("stale", std::slice::from_ref(&x), "project", due);
    let lines_before = fx.horizon().expect("horizon").line_revision();
    first_line(&mut fx);
    first_cut(&mut fx);
    assert!(fx.horizon().expect("horizon").line_revision() > lines_before);
    let events = fx.run.all_events().len();
    fx.settle_daily_at(due);
    assert_eq!(
        holding_events(&fx.run.all_events()[events..]),
        vec![("stale".to_owned(), false)]
    );
    assert!(!fx.run.pins().pins.contains_key(&pin_of(&x)));
}

// ---------------------------------------------------------------------------
// Test 9 and its B15 cases (test 30)
// ---------------------------------------------------------------------------

/// A root archived without the opt-in, then activated with it at day 1,000
/// in a new run on the same store: an archive head whose receipts carry no
/// date.
fn activated(seed: u64, names: &[&str]) -> (Fx<CompactedCanwu>, u64, u64) {
    let mut old = plain(seed);
    archive_early(&mut old, names);
    let first_receipt = *old
        .state()
        .archive_maintenance_receipts
        .keys()
        .next()
        .expect("the first commit's receipt");
    filler(&mut old, days(2));
    let archived = old.state();
    assert!(archived.archive_horizon.is_none());
    let head = archived.archive_head.revision;
    let store = old.store.deep_copy();
    let resource = with_horizon(archived, h());
    let scenario = canwu_api::Scenario::new(
        days(1_000),
        vec![
            canwu_api::EntityRef::Person(canwu_api::PersonId::new(CUSTODIAN)),
            canwu_api::EntityRef::Person(canwu_api::PersonId::new(SECOND)),
            canwu_api::EntityRef::Person(canwu_api::PersonId::new(OUTSIDER)),
        ],
    )
    .with_domain_records(resource.into_records().expect("records"));
    let mut canwu =
        canwu_api::Canwu::new_with_plugins(seed + 1, scenario, &plugins()).expect("activation");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let mut run = canwu.into_compacted().expect("compact");
    run.attach(&store);
    let mut fx = Fx::new(run, store);
    // The first commit under the limit dates the chain from here.
    filler(&mut fx, days(1_000));
    let horizon = fx
        .horizon()
        .expect("the first limited commit creates the horizon");
    assert_eq!(horizon.dated_from, days(1_000));
    assert_eq!(horizon.first_limited_revision, head + 1);
    (fx, head, first_receipt)
}

/// Test 9. Proves that an archive chain from before activation ages from
/// activation: just before `dated_from + H` no line falls past the
/// pre-activation commits (they read as dated at activation), and just
/// after it the line passes them. Also proves activation against horizon
/// state (deviation 7 as the engine settled it): the kernel validates a
/// plugin's records at every registration, load included, so a root
/// carrying a *consistent* `archive_horizon` activates, as does the same
/// root without one, and a root whose records carry an *inconsistent* one
/// (a first limited commit past the head; a filter count with no filter
/// root) is refused with "resource archive horizon state". A build that
/// ages undated receipts from the epoch draws the early line past them; one
/// that refuses consistent state cannot load its own saves; one that
/// accepts inconsistent state activates it; each fails.
#[test]
fn a_chain_from_before_activation_ages_from_activation() {
    let (mut fx, head, _) = activated(1409, &["pre:a", "pre:b"]);
    let first_limited = fx.horizon().expect("horizon").first_limited_revision;
    filler(&mut fx, days(1_001));
    filler(&mut fx, days(1_002));

    let mut early = copy_of(&fx);
    early.settle_at(days(1_000 + H_DAYS - 1));
    let prepared = early.prepare_step(true, None);
    if let Some(prepared) = prepared {
        let open = prepared
            .horizon
            .and_then(|horizon| horizon.open)
            .expect("an opening step");
        assert!(
            open.line_revision < first_limited,
            "no line passes the pre-activation chain before dated_from + H: {open:?}"
        );
    }
    let mut late = copy_of(&fx);
    late.settle_at(days(1_001 + H_DAYS) + SimDuration::hours(1));
    let open = late
        .prepare_step(true, None)
        .and_then(|prepared| prepared.horizon)
        .and_then(|horizon| horizon.open)
        .expect("a line can be drawn");
    assert!(open.line_revision > head, "{open:?}");

    // Activation against horizon state.
    let mut old = plain(1419);
    archive_early(&mut old, &["forged:a"]);
    let mut consistent = with_horizon(old.state(), h());
    let head_revision = consistent.archive_head.revision;
    consistent.archive_horizon = Some(ResourceArchiveHorizonStateV1 {
        dated_from: SimTime::EPOCH,
        line: None,
        cut: None,
        advance: None,
        filter_root: None,
        filter_count: 0,
        first_limited_revision: head_revision,
        prune: None,
    });
    let activate = |records: Vec<canwu_api::DomainRecord>| {
        let scenario = canwu_api::Scenario::new(
            days(1_000),
            [CUSTODIAN, SECOND, OUTSIDER]
                .into_iter()
                .map(|person| canwu_api::EntityRef::Person(canwu_api::PersonId::new(person)))
                .collect(),
        )
        .with_domain_records(records);
        canwu_api::Canwu::new_with_plugins(1420, scenario, &plugins())
    };
    // The control: the same root without the horizon state activates.
    let mut control = consistent.clone();
    control.archive_horizon = None;
    activate(control.into_records().expect("records"))
        .expect("the same root without horizon state activates");
    // A consistent horizon state activates: activation is also every load.
    let records = consistent
        .into_records()
        .expect("a consistent root persists");
    activate(records.clone()).expect("a root with consistent horizon state activates");
    // Inconsistent states, forged in the records (the root refuses to
    // persist one): each is refused, naming the horizon state.
    let forgeries: [(&str, &str, serde_json::Value); 2] = [
        (
            "a first limited commit past the head",
            "first_limited_revision",
            serde_json::json!(head_revision + 1),
        ),
        (
            "a filter count with no filter root",
            "filter_count",
            serde_json::json!(1),
        ),
    ];
    for (what, field, value) in forgeries {
        let mut forged = records.clone();
        let found: usize = forged
            .iter_mut()
            .map(|record| set_horizon_field(&mut record.payload, field, &value))
            .sum();
        assert_eq!(found, 1, "{what}: one horizon state in the records");
        let error = activate(forged)
            .err()
            .unwrap_or_else(|| panic!("{what}: an inconsistent archive_horizon was activated"));
        assert!(
            error.message.contains("resource archive horizon state"),
            "{what}: the refusal names the horizon state: {error:?}"
        );
    }
}

/// Sets `field` of every `archive_horizon` object under `value` to `to`;
/// returns how many it set.
fn set_horizon_field(value: &mut serde_json::Value, field: &str, to: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Object(map) => {
            let mut set = 0;
            if let Some(serde_json::Value::Object(horizon)) = map.get_mut("archive_horizon")
                && horizon.contains_key(field)
            {
                horizon.insert(field.to_owned(), to.clone());
                set += 1;
            }
            set + map
                .iter_mut()
                .filter(|(key, _)| key.as_str() != "archive_horizon")
                .map(|(_, child)| set_horizon_field(child, field, to))
                .sum::<usize>()
        }
        serde_json::Value::Array(items) => items
            .iter_mut()
            .map(|child| set_horizon_field(child, field, to))
            .sum(),
        _ => 0,
    }
}

/// Test 30, B15 case 1 and S29. Proves, on a root activated with an archive
/// head, that a checked restore before the first moving cut passes (the
/// pre-activation entries read as `F − 1`, at or after cut 1, so they are
/// window keys, not stale), and that a target cut below
/// `first_limited_revision` is refused at prepare. A build that reads
/// entries without `r` as stale fails the audit here.
#[test]
fn a_close_in_steps_b15_restore_before_the_first_moving_cut() {
    let (mut fx, head, _) = activated(1431, &["b15:a"]);
    filler(&mut fx, days(1_000 + H_DAYS + 10));
    let steps = fx.advance(None);
    assert!(!steps.is_empty());
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), 1);
    fx.prune_all();
    let save = fx.save();
    let restored = save.restore(&fx.store).expect("restores");
    check_resource_archive_restore(&restored, &fx.store, &fx.store.floor()).expect("restore check");
    audit(&restored, &fx.store).expect("the pre-activation entries are window keys");
    // S29: a cut below the first limited revision is not a legal target.
    filler(&mut fx, days(1_000 + H_DAYS + 40));
    fx.settle_at(days(1_000 + 2 * H_DAYS + 20));
    let pins = fx.run.pins();
    let refused = fx.state().prepare_resource_archive_horizon(
        fx.candidate_limit,
        fx.budget,
        true,
        &fx.store,
        fx.now(),
        Some(head),
        &pins,
    );
    let Err(ResourceError::InvalidDefinition(message)) = refused else {
        panic!("a cut below F is refused as an invalid input: {refused:?}");
    };
    assert_eq!(message, "the requested cut is not a legal target");

    // S29: the first cut past F prunes the entries without `r`.
    let pre = outcome_key("b15:a");
    let digest = resource_archive_lookup_key_digest(&pre).expect("digest");
    let entry = index_entry(&fx, &digest).expect("the pre-activation entry");
    assert_eq!(entry.r, None, "written before the limit");
    let steps = fx.advance(None);
    assert!(
        fx.horizon().expect("horizon").cut_revision() > head,
        "the cut passes F − 1"
    );
    assert!(steps.last().is_some_and(Step::closes));
    let pruned: BTreeSet<String> = fx
        .prune_all()
        .into_iter()
        .flat_map(|step| {
            step.prepared
                .horizon
                .map(|horizon| horizon.pruned)
                .unwrap_or_default()
        })
        .collect();
    assert!(pruned.contains(&digest), "the entry without r is pruned");
    assert!(
        index_entry(&fx, &digest).is_none(),
        "and gone from the index"
    );
    assert!(is_filtered(&fx.outcome_answer(&key("b15:a"))));
    audit(&fx.run, &fx.store).expect("the pruned root audits");
}

/// The head index's entry for `digest`, stale or not.
fn index_entry(fx: &Fx<CompactedCanwu>, digest: &str) -> Option<ResourceArchiveLookupEntryV1> {
    let root = fx.state().archive_head.directory_root?;
    let bytes = fx
        .store
        .get(RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE, &root)
        .expect("the head directory");
    let directory: ResourceArchiveIndexDirectoryV1 =
        serde_json::from_slice(&bytes).expect("the head directory decodes");
    find_resource_archive_lookup_entry(&fx.store, &directory.lookup_root, digest)
        .expect("index lookup")
}

/// B15 case 2's three checks: the pre-activation `Outcome` key is `Found`,
/// the pre-activation receipt is `Found`, and a duplicate of the key is
/// refused at command admission.
fn assert_pre_activation_answers(fx: &mut Fx<CompactedCanwu>, receipt: u64, when: &str) {
    let found = fx.outcome_answer(&key("b15:b"));
    assert!(
        matches!(found, ArchivedRecordV1::Found(_)),
        "{when}: {found:?}"
    );
    let receipt = ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(receipt);
    let answer = fx.record_answer(&receipt);
    assert!(
        matches!(answer, ArchivedRecordV1::Found(_)),
        "{when}: {answer:?}"
    );
    let request = ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
        operation_key: key("b15:b"),
        expected_state_revision: fx.state().state_revision,
        at: fx.now(),
        candidate_limit: 3,
    });
    let CommandAttemptOutcome::Rejected { error } = fx.resource_command(request) else {
        panic!("{when}: a duplicate of a pre-activation key was admitted");
    };
    assert_eq!(error.code, ErrorCode::IdempotencyConflict, "{when}");
}

/// Test 30, B15 case 2 (N34). Proves that a close that does not move the
/// cut opens no prune pass and prunes nothing: afterwards a pre-activation
/// `Outcome` key is `Found` and its duplicate is refused, and a
/// pre-activation key of another kind (its commit's receipt) is `Found`;
/// and the same three hold again after the month's prune steps, a save and
/// a sweep. A build that prunes the `F − 1` entries at a no-move close, or
/// a manifest that leaves the pre-activation (`r: None`) pages unmarked
/// until the first moving cut (so the sweep deletes them), fails here.
#[test]
fn a_close_in_steps_b15_a_no_move_close_prunes_nothing() {
    let (mut fx, _, first_receipt) = activated(1432, &["b15:b"]);
    filler(&mut fx, days(1_000 + H_DAYS + 10));
    fx.advance(None);
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), 1);
    assert!(
        fx.horizon().expect("horizon").prune.is_none(),
        "no pass opens"
    );
    assert_pre_activation_answers(&mut fx, first_receipt, "after the no-move close");
    assert!(fx.prune_all().is_empty(), "no prune step is due");
    let save = fx.save();
    let swept = fx.sweep(&save);
    println!("the sweep deleted {swept:?}");
    assert_pre_activation_answers(&mut fx, first_receipt, "after the sweep");
    let restored = save.restore(&fx.store).expect("restores after the sweep");
    audit(&restored, &fx.store).expect("the swept root audits");
}

/// Test 30, B15 case 3. Proves that a pinned pre-activation record is in
/// `R` at `F − 1` and is carried at the first moving cut, that the close
/// passes the pin check, and that its holder's record restores after the
/// sweep. A build that leaves entries without `r` out of `R` closes past
/// the pin (`PinNotCarried` at apply), so the test fails.
#[test]
fn a_close_in_steps_b15_a_pinned_pre_activation_record_is_carried() {
    let (mut fx, _, _) = activated(1433, &["b15:c"]);
    let x = outcome_key("b15:c");
    fx.set_pins(&[pin(&x, "project")]);
    filler(&mut fx, days(1_000 + H_DAYS + 10));
    fx.advance(None);
    fx.prune_all();
    filler(&mut fx, days(1_000 + H_DAYS + 40));
    fx.settle_at(days(1_000 + 2 * H_DAYS + 20));
    let steps = fx.advance(None);
    assert!(fx.horizon().expect("horizon").cut_revision() > 1);
    assert!(steps.iter().any(|step| step.prepared.carried.contains(&x)));
    assert_eq!(steps.last().expect("close").receipt.dangling_pins, Some(0));
    fx.prune_all();
    let save = fx.save();
    fx.sweep(&save);
    let restored = save.restore(&fx.store).expect("restores");
    check_resource_archive_restore(&restored, &fx.store, &fx.store.floor()).expect("check");
    assert!(matches!(
        archived_resource_terminal_record(&state(&restored), &fx.store, &x).expect("lookup"),
        ArchivedRecordV1::Found(_)
    ));
}

// ---------------------------------------------------------------------------
// Test 10
// ---------------------------------------------------------------------------

/// Test 10, in the part a compile-only worker can write. Proves that
/// without the opt-in no horizon code path runs: no horizon state, no
/// filter page, no receipt or batch field of G-140 set, lookup entries
/// without `r`, and the horizon prepare refused for want of the limit. The
/// literal comparison with 0.31.0 objects (S12) needs bytes recorded from a
/// 0.31.0 run and is not written here.
#[test]
fn without_the_opt_in_nothing_changes() {
    let mut fx = plain(1410);
    archive_early(&mut fx, &["plain:a", "plain:b"]);
    fx.settle_at(days(400));
    let prepared = {
        fx.allocate("plain:c");
        fx.commit()
    };
    assert!(prepared.horizon.is_none());
    assert!(prepared.carried.is_empty());
    assert!(prepared.carried_blobs.is_empty());
    assert!(prepared.filter_pages.is_empty());
    assert!(prepared.superseded_filter_pages.is_empty());
    assert_eq!(prepared.lookup_revision, None);
    for page in prepared.lookup_pages.values() {
        assert!(page.entries.iter().all(|entry| entry.r.is_none()));
    }
    let state = fx.state();
    assert!(state.archive_horizon.is_none());
    for receipt in state.archive_maintenance_receipts.values() {
        assert_eq!(receipt.carry_chunk, None);
        assert_eq!(receipt.dangling_pins, None);
        assert_eq!(receipt.horizon_refusal, None);
    }
    assert!(
        fx.store
            .ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE)
            .is_empty()
    );
    assert!(
        marked(
            &fx.run.manifest(&fx.store),
            RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE
        )
        .is_empty()
    );
    assert!(resource_archive_horizon(&fx.run).expect("query").is_none());
    assert_eq!(
        resource_archive_sweep_floor(&fx.run).expect("floor"),
        ArchiveSweepFloorV1::default()
    );
    let pins = fx.run.pins();
    assert!(
        state
            .prepare_resource_archive_horizon(1, fx.budget, true, &fx.store, fx.now(), None, &pins)
            .is_err()
    );

    // The encoded bytes: no G-140 key in any stored archive object, in the
    // root's records or in the root itself (r1b R12).
    let mut seen = G140Shapes::default();
    for (namespace, objects) in fx.store.resource_objects() {
        for (id, bytes) in objects {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).expect("archive objects are JSON");
            seen.assert_absent(&value, &format!("{namespace}/{id}"));
        }
    }
    let records = state.clone().into_records().expect("the root's records");
    seen.assert_absent(
        &serde_json::to_value(&records).expect("records encode"),
        "the root's records",
    );
    seen.assert_absent(
        &serde_json::to_value(&state).expect("the root encodes"),
        "the root",
    );
    assert!(
        seen.receipts > 0
            && seen.directories > 0
            && seen.entries > 0
            && seen.limits > 0
            && seen.states > 0,
        "every shape was checked: {seen:?}"
    );
}

/// The JSON shapes test 10 checks for G-140 keys, and how many of each it
/// saw.
#[derive(Debug, Default)]
struct G140Shapes {
    receipts: usize,
    directories: usize,
    entries: usize,
    limits: usize,
    states: usize,
}

impl G140Shapes {
    /// Asserts that no object in `value` of a G-140-extended shape holds a
    /// G-140 key: receipts (`revision`, `applied_at`, `head_record_count`,
    /// `carry_chunk`, `dangling_pins`, `horizon_refusal`), directories
    /// (`horizon`, `carried`), lookup entries (`r`), limits and the root
    /// (`archive_horizon`).
    fn assert_absent(&mut self, value: &serde_json::Value, what: &str) {
        match value {
            serde_json::Value::Object(map) => {
                let has = |key: &str| map.contains_key(key);
                let absent = |shape: &str, keys: &[&str]| {
                    for key in keys {
                        assert!(!has(key), "{what}: a {shape} holds the G-140 key {key}");
                    }
                };
                if has("retention_handle_id") && has("disposition") {
                    self.receipts += 1;
                    absent(
                        "receipt",
                        &[
                            "revision",
                            "applied_at",
                            "head_record_count",
                            "carry_chunk",
                            "dangling_pins",
                            "horizon_refusal",
                        ],
                    );
                }
                if has("lookup_root") && has("membership_pages") {
                    self.directories += 1;
                    absent("directory", &["horizon", "carried"]);
                }
                if has("k") && has("b") && has("o") {
                    self.entries += 1;
                    absent("lookup entry", &["r"]);
                }
                if has("max_archive_candidates") {
                    self.limits += 1;
                    absent("limits", &["archive_horizon"]);
                }
                if has("archive_head") && has("terminal_archive_candidates") {
                    self.states += 1;
                    absent("root", &["archive_horizon"]);
                }
                for child in map.values() {
                    self.assert_absent(child, what);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    self.assert_absent(item, what);
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Test 21
// ---------------------------------------------------------------------------

/// Test 21, the self-line (S3.6). Proves that when every commit is older
/// than `now − H`, the line is the head commit itself. A build that needs a
/// commit dated at or after the line's time draws no line, or one past the
/// head, so it fails.
#[test]
fn the_line_is_the_head_when_every_commit_is_older() {
    let mut fx = opted(1421);
    archive_early(&mut fx, &["self:a"]);
    filler(&mut fx, days(5));
    let head = fx.state().archive_head.revision;
    fx.settle_at(days(5 + H_DAYS + 100));
    let prepared = fx.prepare_step(true, None).expect("a line can be drawn");
    let open = prepared
        .horizon
        .as_ref()
        .and_then(|horizon| horizon.open.clone())
        .expect("an opening step");
    assert_eq!(open.line_revision, head);
    let step = fx.apply_step(prepared);
    assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
    assert_eq!(fx.horizon().expect("horizon").line_revision(), head);
}

// ---------------------------------------------------------------------------
// Test 29
// ---------------------------------------------------------------------------

/// A run cut at revision `cut` with the host's choice of cut.
fn cut_at(seed: u64, cut: u64) -> Fx<CompactedCanwu> {
    let mut fx = opted(seed);
    for day in 1..=6 {
        filler(&mut fx, days(day));
    }
    // The first line is the commit of day 6.
    fx.settle_at(days(H_DAYS + 5) + SimDuration::hours(12));
    fx.advance(None);
    fx.prune_all();
    filler(&mut fx, days(H_DAYS + 20));
    fx.settle_at(days(2 * H_DAYS + 10));
    fx.advance(Some(cut));
    fx.prune_all();
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), cut);
    fx
}

/// Test 29. Proves the persistence contract of the floor key (N13, N21): a
/// hand-written floor record holding `"canwu-resource/archive": 5` refuses a
/// save cut at 3 with `ArchiveBehindHorizon` and passes one cut at 5. The
/// key must never change after G-140 ships (D18): a renamed key reads as
/// base 1 and passes the first save, so the test fails.
#[test]
fn a_floor_record_written_by_hand_refuses_a_swept_save() {
    // Written by hand, as a host stores it beside its saves. Never change
    // these keys: saves written by G-140 hosts name them.
    let floor: ArchiveSweepFloorV1 = serde_json::from_str(
        r#"{ "bases": { "canwu-fiscal/archive": 2, "canwu-resource/archive": 5 } }"#,
    )
    .expect("the floor record decodes");
    assert_eq!(floor.base(RESOURCE_ARCHIVE_FLOOR_KEY), 5);
    for (cut, refused) in [(3, true), (5, false)] {
        let mut fx = cut_at(1429 + cut, cut);
        let save = fx.save();
        let restored = save.restore(&fx.store).expect("restores");
        let result = check_resource_archive_restore(&restored, &fx.store, &floor);
        if refused {
            assert_eq!(code_of(result), Some(ErrorCode::ArchiveBehindHorizon));
        } else {
            result.expect("a save cut at the floor passes");
        }
    }
}

// ---------------------------------------------------------------------------
// Test 13
// ---------------------------------------------------------------------------

/// Test 13, on `Canwu`. Proves that a run with horizon commits, among them
/// an advance whose carry takes two chunks, replays exactly from its
/// journal with the store attached: the same state hash and the same
/// boundary head hash, which chains every boundary's digest. A build whose
/// horizon checks read anything the journal does not fix (the host's pins,
/// the wall clock, the cache) diverges, so the test fails.
#[test]
fn exact_replay_of_a_sealed_run_with_horizon_commits() {
    let mut fx = opted_full(1413);
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 2,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    let names = ["replay:a", "replay:b", "replay:c", "replay:d"];
    archive_early(&mut fx, &names);
    let pins: Vec<_> = names[..3]
        .iter()
        .map(|name| pin(&outcome_key(name), "project"))
        .collect();
    fx.set_pins(&pins);
    first_line(&mut fx);
    let steps = first_cut(&mut fx);
    let chunks = steps
        .iter()
        .filter(|step| !step.prepared.carried.is_empty())
        .count();
    assert!(chunks >= 2, "the carry takes two chunks: {chunks}");
    let replayed = replay_resource_from_journal_with_archive_store(
        &plugins(),
        &fx.run.replay_journal(),
        Arc::new(fx.store.clone()),
    )
    .expect("exact replay");
    assert_eq!(replayed.state_hash(), fx.run.state_hash());
    assert_eq!(replayed.head_hash(), fx.run.head_hash());
    assert_eq!(state(&replayed), fx.state());
}

// ---------------------------------------------------------------------------
// Test 12
// ---------------------------------------------------------------------------

/// Test 12. Proves that the manifest marks only what a live run reads, and
/// agrees with the host's drops, with a stale batch and an abandoned batch
/// in the store: no page the host drops (F372) is marked; during an advance
/// the marks hold the filter in force and the staged tree; after a close
/// and before the sweep the store also holds the replaced in-force pages,
/// unmarked, and nothing else unmarked but the stale and abandoned batches'
/// objects; after the sweep store and marks agree exactly. A manifest that
/// marks the staged tree late, or the replaced pages, or a drop list that
/// names live pages, fails one of these.
#[test]
fn the_manifest_marks_only_the_window_and_agrees_with_host_drops() {
    let mut fx = opted(1412);
    let early: Vec<String> = (0..120).map(|index| format!("marks:{index}")).collect();
    let early_refs: Vec<&str> = early.iter().map(String::as_str).collect();
    archive_early(&mut fx, &early_refs);
    first_line(&mut fx);
    // The pinned records are archived at day 300, between the second line
    // (day 190) and the third (drawn at day 550, the last commit at or
    // before day 370): the third cut, at day 740, carries them.
    fx.settle_at(days(300));
    let pinned: Vec<_> = (0..40)
        .map(|index| {
            let name = format!("marks:pinned:{index}");
            fx.allocate(&name);
            outcome_key(&name)
        })
        .collect();
    fx.commit_all();
    fx.set_pins(
        &pinned
            .iter()
            .map(|record| pin(record, "project"))
            .collect::<Vec<_>>(),
    );
    first_cut(&mut fx);
    let save = fx.save();
    fx.sweep(&save);
    assert!(fx.horizon().expect("horizon").filter_root.is_some());

    // A stale batch: two commits prepared from one root, the second stale.
    fx.settle_at(days(2 * H_DAYS + 30));
    for index in 0..3 {
        fx.allocate(&format!("marks:stale:{index}"));
    }
    let hot = fx.state();
    let count = hot.terminal_archive_candidates.len();
    let first = hot
        .prepare_resource_archive(count, &fx.store)
        .expect("first");
    let second = hot
        .prepare_resource_archive(count - 1, &fx.store)
        .expect("second");
    let first_ingress = enqueue_resource_archive(&mut fx.run, &first, &fx.store).expect("first");
    let second_ingress = enqueue_resource_archive(&mut fx.run, &second, &fx.store).expect("second");
    fx.settle();
    assert_eq!(
        fx.receipt_of(&second_ingress.retention_handle_id)
            .disposition,
        ResourceArchiveMaintenanceDispositionV1::RejectedStale
    );
    // The retention handle names no lookup page: a batch's lookup pages
    // are its own list.
    let mut stale_objects = second.retention.object_ids.clone();
    stale_objects.insert(
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned(),
        second.lookup_pages.keys().cloned().collect(),
    );
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &first_ingress).expect("ack");
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &second_ingress).expect("ack");
    fx.settle();
    // The first commit applied, outside `Fx::commit`: its drops are the
    // host's too.
    fx.note_drops(&first);
    // An abandoned batch: stored and read back, never queued.
    fx.allocate("marks:abandoned");
    let hot = fx.state();
    let abandoned = hot
        .prepare_resource_archive(hot.terminal_archive_candidates.len(), &fx.store)
        .expect("prepare");
    abandoned
        .store_and_verify(&fx.store)
        .expect("stored and verified");
    fx.store
        .finalize_resource_archive_retention(
            &abandoned.retention.id,
            ResourceArchiveRetentionPhaseV1::Abandoned,
        )
        .expect("abandon");
    let mut abandoned_objects = abandoned.retention.object_ids.clone();
    abandoned_objects.insert(
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned(),
        abandoned.lookup_pages.keys().cloned().collect(),
    );
    let leftovers = |namespace: &str| -> BTreeSet<String> {
        stale_objects
            .get(namespace)
            .into_iter()
            .chain(abandoned_objects.get(namespace))
            .flatten()
            .cloned()
            .collect()
    };

    // The stale receipt and the abandoned record go into the window before
    // the advances, so no commit of theirs is left for the steps.
    fx.commit_all();

    // The second cutting advance (cut at the second line) carries nothing
    // pinned; the third, at day 740, carries the 40 pinned keys in chunks.
    filler(&mut fx, days(3 * H_DAYS + 10));
    // The pages of the filter in force before the second advance: those it
    // replaces stay in the store, unmarked, until the next sweep.
    let first_root = fx.horizon().expect("horizon").filter_root;
    let (first_pages, _) = filter_tree(&fx.store, first_root.as_deref());
    let second: Vec<_> = fx
        .advance(None)
        .into_iter()
        .flat_map(|step| step.prepared.carried)
        .collect();
    assert!(
        second.is_empty(),
        "the second cut carries nothing: {second:?}"
    );
    fx.prune_all();
    filler(&mut fx, days(3 * H_DAYS + 40));
    fx.settle_at(days(4 * H_DAYS + 20));
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 16,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    let in_force = fx.horizon().expect("horizon").filter_root;
    let (in_force_pages, _) = filter_tree(&fx.store, in_force.as_deref());
    let cut_before = fx.horizon().expect("horizon").cut_revision();
    let mut step = fx.step(true, None).expect("an advance opens");
    assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
    let mut carried: Vec<ResourceTerminalRecordKeyV1> = step.prepared.carried.clone();
    let mut steps = 1;
    while !step.closes() {
        let pending: BTreeSet<String> = fx.pending_drops.values().flatten().cloned().collect();
        let manifest = fx.run.manifest(&fx.store);
        let mut all_marks = marked(&manifest, RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE);
        all_marks.extend(marked(&manifest, RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE));
        assert!(pending.is_disjoint(&all_marks), "a dropped page is marked");
        let horizon = fx.horizon().expect("horizon");
        let staged = horizon
            .advance
            .as_ref()
            .and_then(|advance| advance.staged_filter_root.clone());
        let (staged_pages, _) = filter_tree(&fx.store, staged.as_deref());
        let filter_marks = marked(&manifest, RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE);
        assert!(
            in_force_pages.is_subset(&filter_marks),
            "the filter in force is marked"
        );
        assert!(
            staged_pages.is_subset(&filter_marks),
            "the staged tree is marked"
        );
        step = fx.step(false, None).expect("the advance continues");
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
        carried.extend(step.prepared.carried.iter().cloned());
        steps += 1;
    }
    assert!(
        fx.horizon().expect("horizon").cut_revision() > cut_before,
        "the third advance moves the cut"
    );
    let carried_set: BTreeSet<_> = carried.iter().cloned().collect();
    assert_eq!(carried.len(), carried_set.len(), "each key is carried once");
    assert_eq!(
        carried_set,
        pinned.iter().cloned().collect::<BTreeSet<_>>(),
        "the third advance carries exactly the pinned keys"
    );
    assert!(steps >= 3, "the carry takes several steps: {steps}");
    fx.prune_all();

    // After the close, before the sweep.
    let pending: BTreeSet<String> = fx.pending_drops.values().flatten().cloned().collect();
    let manifest = fx.run.manifest(&fx.store);
    for namespace in [
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
    ] {
        assert!(
            pending.is_disjoint(&marked(&manifest, namespace)),
            "{namespace}"
        );
    }
    fx.drop_superseded();
    let manifest = fx.run.manifest(&fx.store);
    let new_root = fx.horizon().expect("horizon").filter_root;
    let (new_pages, _) = filter_tree(&fx.store, new_root.as_deref());
    let filter_marks = marked(&manifest, RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE);
    assert!(new_pages.is_subset(&filter_marks));
    let unmarked_filter: BTreeSet<String> = fx
        .store
        .ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE)
        .difference(&filter_marks)
        .cloned()
        .collect();
    // The in-force pages each close since the last sweep replaced: the
    // second advance's and the third's.
    let replaced: BTreeSet<String> = in_force_pages
        .union(&first_pages)
        .filter(|page| !new_pages.contains(*page))
        .cloned()
        .collect();
    assert!(
        unmarked_filter.is_subset(&replaced),
        "only replaced in-force pages are unmarked: {unmarked_filter:?}"
    );
    let lookup_marks = marked(&manifest, RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE);
    let unmarked_lookup: BTreeSet<String> = fx
        .store
        .ids(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE)
        .difference(&lookup_marks)
        .cloned()
        .collect();
    assert!(
        unmarked_lookup.is_subset(&leftovers(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE)),
        "{unmarked_lookup:?}"
    );

    // After the sweep, store and marks agree.
    let save = fx.save();
    fx.sweep(&save);
    let manifest = fx.run.manifest(&fx.store);
    for namespace in [
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
    ] {
        assert_eq!(
            fx.store.ids(namespace),
            marked(&manifest, namespace),
            "{namespace}"
        );
    }
    audit(&fx.run, &fx.store).expect("the swept store audits");
}

// ---------------------------------------------------------------------------
// Test 17
// ---------------------------------------------------------------------------

/// Archives `count` outcome records early, 200 a boundary, and returns their
/// keys in order.
fn many_early(
    fx: &mut Fx<CompactedCanwu>,
    prefix: &str,
    count: usize,
) -> Vec<ResourceTerminalRecordKeyV1> {
    fx.settle_at(days(1));
    let mut records = Vec::with_capacity(count);
    let mut batch = 0;
    while records.len() < count {
        let wanted = (count - records.len()).min(200);
        let keys = fx.allocate_batch(&format!("{prefix}:{batch}"), wanted);
        records.extend(keys.into_iter().map(ResourceTerminalRecordKeyV1::Outcome));
        fx.commit_all();
        batch += 1;
    }
    records
}

/// Opens an advance with the cut `cut` and steps it until it closes.
fn advance_to(fx: &mut Fx<CompactedCanwu>, cut: u64) -> Vec<Step> {
    let steps = fx.advance(Some(cut));
    assert!(steps.last().is_some_and(Step::closes), "the advance closes");
    steps
}

/// A lookup path's bound (fix pass 7): one page a level, from the root at
/// prefix "" to a leaf at a full 64-nibble digest, so at most
/// `MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH + 1` pages (`archive.rs`, the depth's
/// rustdoc), each at most `MAX_RESOURCE_ARCHIVE_LOOKUP_PAGE_BYTES` (a larger
/// page is refused before it is decoded): 65 x 4,096 = 266,240 bytes.
const LOOKUP_PATH_BOUND: u64 =
    (MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH as u64 + 1) * MAX_RESOURCE_ARCHIVE_LOOKUP_PAGE_BYTES as u64;
/// A source blob's bound (fix pass 7): at most
/// `MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES` records, each at most
/// `ResourceLimitsV1::MAX_HOT_RECORD_BYTES`: 256 x 65,536 = 16 MiB (the
/// blob's few envelope bytes aside). Revision 7 (N24) reads a carry blob
/// whole, whatever the write limit splits. It holds while records stay
/// within `MAX_HOT_RECORD_BYTES` (64 KiB), which the engine does not enforce
/// yet: [`report_declined`] asserts it of every record in the test's store
/// (CM Design, fix pass 8, (a)).
const BLOB_BOUND: u64 =
    MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES as u64 * ResourceLimitsV1::MAX_HOT_RECORD_BYTES as u64;
/// A filter insert's bound (fix pass 7): one page a level, depth 0 to
/// `MAX_RESOURCE_ARCHIVE_FILTER_DEPTH`, and under a page an earlier step
/// staged, the page in force at the same position too, each at most
/// `MAX_RESOURCE_ARCHIVE_FILTER_PAGE_BYTES`: 2 x 129 x 4,096 = 1,056,768
/// bytes.
const FILTER_INSERT_BOUND: u64 = 2
    * (MAX_RESOURCE_ARCHIVE_FILTER_DEPTH as u64 + 1)
    * MAX_RESOURCE_ARCHIVE_FILTER_PAGE_BYTES as u64;

/// The stated bound of a declined unit of `unit`'s kind (CM Design ruling
/// 3, (a): a step passes the read limit by at most one declined unit, its
/// sizing reads included). `directories` is what the step read of the
/// commit-directory chain, which only a leaving record's sizing includes:
/// - a carry unit: its source blob, and the lookup paths of its keys read
///   before one did not fit, at most every key of the blob, each a whole
///   path: `BLOB_BOUND + MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES x
///   LOOKUP_PATH_BOUND`;
/// - a leaving record: the directories, its blob and its key's filter
///   insert: `directories + BLOB_BOUND + FILTER_INSERT_BOUND`. The
///   directories enter as read; their count is checked on its own against
///   the commits between the previous cut and the line
///   ([`check_directory_chain`]);
/// - a prune leaf: the leaf and the interior pages above it, one lookup
///   path: `LOOKUP_PATH_BOUND`;
/// - a selected key: its lookup path, `LOOKUP_PATH_BOUND`.
fn declined_bound(unit: ResourceArchiveDeclinedUnitV1, directories: u64) -> u64 {
    match unit {
        ResourceArchiveDeclinedUnitV1::CarryBlob => {
            BLOB_BOUND + MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES as u64 * LOOKUP_PATH_BOUND
        }
        ResourceArchiveDeclinedUnitV1::LeavingRecord => {
            directories + BLOB_BOUND + FILTER_INSERT_BOUND
        }
        ResourceArchiveDeclinedUnitV1::PruneLeaf | ResourceArchiveDeclinedUnitV1::SelectedKey => {
            LOOKUP_PATH_BOUND
        }
    }
}

thread_local! {
    /// The largest declined unit of each kind this test's steps turned
    /// down, with its bound (fix pass 7).
    static DECLINED: std::cell::RefCell<BTreeMap<ResourceArchiveDeclinedUnitV1, (u64, u64)>> =
        std::cell::RefCell::default();
    /// The largest directory chain a declined leaving record read (fix pass
    /// 8).
    static CHAIN: std::cell::RefCell<Option<DirectoryChain>> = const {
        std::cell::RefCell::new(None)
    };
}

/// The commit directories one step's prepare read (fix pass 8).
#[derive(Clone, Copy, Debug)]
struct DirectoryChain {
    /// Bytes of the directories read.
    bytes: u64,
    /// Directories read.
    count: u64,
    /// The largest of them, in bytes.
    largest: u64,
    /// Commits between the previous cut and the line, both included, on a
    /// step of an open advance; `None` on the opening step, whose line
    /// search walks the chain from the head.
    commits: Option<u64>,
}

/// The commit directories in `loads`, sized from `objects`, with the
/// advance's range from `before` (the horizon before the step).
fn directory_chain(
    loads: &ObjectLoads,
    objects: &BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    before: &ResourceArchiveHorizonStateV1,
) -> DirectoryChain {
    let sizes: Vec<u64> = loads
        .keys()
        .filter(|(namespace, _)| namespace == RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
        .filter_map(|(namespace, id)| objects.get(namespace).and_then(|ids| ids.get(id)))
        .map(|bytes| bytes.len() as u64)
        .collect();
    DirectoryChain {
        bytes: sizes.iter().sum(),
        count: sizes.len() as u64,
        largest: sizes.iter().copied().max().unwrap_or(0),
        commits: before
            .advance
            .as_ref()
            .map(|_| before.line_revision() + 1 - before.cut_revision()),
    }
}

/// The directory-chain bound of a declined leaving record (CM Design, fix
/// pass 8, (a)): (commits between the previous cut and the line) x the
/// directory page limit. The walk reads one directory a commit of that
/// range; the step also reads the head's directory, which may lie past the
/// line, for the previous receipt's lookup path, hence `commits + 1`
/// directories. The engine has no directory byte limit (the lookup's
/// rustdoc in `archive.rs`: "the directory and the blob are not" bounded in
/// bytes), so only the count is checked and the bytes are printed beside
/// it.
fn check_directory_chain(chain: DirectoryChain) {
    if let Some(commits) = chain.commits {
        assert!(
            chain.count <= commits + 1,
            "STOP to CM Design: a declined leaving record's step read {} directories, over the \
             {commits} commits between the previous cut and the line plus the head",
            chain.count
        );
    }
    CHAIN.with(|largest| {
        let mut largest = largest.borrow_mut();
        if largest.is_none_or(|seen| chain.bytes >= seen.bytes) {
            *largest = Some(chain);
        }
    });
}

/// Checks a step's declined unit against its kind's stated bound and keeps
/// the largest of each kind. A unit over its bound is a STOP to CM Design,
/// never a bound to loosen. `chain` is what the step's prepare read of the
/// commit-directory chain.
fn check_declined(estimate: &ResourceArchiveStepEstimateV1, chain: DirectoryChain) {
    let directories = chain.bytes;
    let Some(unit) = estimate.declined_unit else {
        assert_eq!(
            estimate.declined_read_bytes, 0,
            "declined reads with no declined unit"
        );
        return;
    };
    if unit == ResourceArchiveDeclinedUnitV1::LeavingRecord {
        check_directory_chain(chain);
    }
    let bound = declined_bound(unit, directories);
    assert!(
        estimate.declined_read_bytes <= bound,
        "STOP to CM Design: a declined {unit:?} read {} bytes, over its stated bound {bound}",
        estimate.declined_read_bytes
    );
    DECLINED.with(|declined| {
        let mut declined = declined.borrow_mut();
        let largest = declined.entry(unit).or_insert((0, bound));
        if estimate.declined_read_bytes >= largest.0 {
            *largest = (estimate.declined_read_bytes, bound);
        }
    });
}

/// Prints one line per declined-unit kind: the largest seen in this test
/// and its stated bound, and the largest directory chain a declined leaving
/// record read beside its bound; then forgets them. Asserts that every
/// record in `store` is within `MAX_HOT_RECORD_BYTES`, on which the blob
/// bound rests (CM Design, fix pass 8, (a)).
fn report_declined(test: &str, store: &Store) {
    let mut records = 0_u64;
    let mut largest_record = 0_u64;
    for bytes in store
        .resource_objects()
        .get(RESOURCE_ARCHIVE_BLOB_NAMESPACE)
        .into_iter()
        .flat_map(BTreeMap::values)
    {
        let blob: ResourceArchiveBlobV1 = serde_json::from_slice(bytes).expect("a blob decodes");
        for record in &blob.records {
            let size = serde_json::to_vec(record).expect("a record encodes").len() as u64;
            assert!(
                size <= ResourceLimitsV1::MAX_HOT_RECORD_BYTES as u64,
                "STOP to CM Design: a stored record of {size} bytes is over MAX_HOT_RECORD_BYTES, \
                 on which the blob bound rests"
            );
            records += 1;
            largest_record = largest_record.max(size);
        }
    }
    println!(
        "{test}: {records} stored records, largest {largest_record} bytes, bound {}",
        ResourceLimitsV1::MAX_HOT_RECORD_BYTES
    );
    match CHAIN.with(|chain| chain.borrow_mut().take()) {
        Some(chain) => println!(
            "{test}: declined leaving record's directory chain: measured {} bytes in {} \
             directories (largest {} bytes); bound {} directories (commits between the previous \
             cut and the line, plus the head) x the directory page limit, which the engine does \
             not define",
            chain.bytes,
            chain.count,
            chain.largest,
            chain.commits.map_or_else(
                || "unchecked (opening step)".to_owned(),
                |commits| (commits + 1).to_string()
            ),
        ),
        None => println!("{test}: declined leaving record's directory chain: none seen"),
    }
    let largest = DECLINED.with(|declined| std::mem::take(&mut *declined.borrow_mut()));
    for unit in [
        ResourceArchiveDeclinedUnitV1::CarryBlob,
        ResourceArchiveDeclinedUnitV1::LeavingRecord,
        ResourceArchiveDeclinedUnitV1::PruneLeaf,
        ResourceArchiveDeclinedUnitV1::SelectedKey,
    ] {
        match largest.get(&unit) {
            Some((bytes, bound)) => {
                println!("{test}: declined {unit:?}: largest {bytes} bytes, bound {bound}");
            }
            None => println!("{test}: declined {unit:?}: none seen"),
        }
    }
}

/// [`Fx::advance`] to `cut` (or the default), keeping each step's budget
/// accounting: the steps, and what each step's prepare charged.
fn advance_charged(
    fx: &mut Fx<CompactedCanwu>,
    cut: Option<u64>,
) -> (Vec<Step>, Vec<ResourceArchiveStepEstimateV1>) {
    let mut steps = Vec::new();
    let mut estimates = Vec::new();
    let mut open = true;
    loop {
        let objects = fx.store.resource_objects();
        let state = fx.state();
        let pins = fx.run.pins();
        let before = fx.horizon().expect("horizon");
        fx.store.take_host_loads();
        let (prepared, estimate) = state
            .prepare_resource_archive_horizon_estimated(
                fx.candidate_limit,
                fx.budget,
                open,
                &fx.store,
                fx.now(),
                if open { cut } else { None },
                &pins,
            )
            .expect("prepare a horizon step")
            .expect("a step is due");
        check_declined(
            &estimate,
            directory_chain(&fx.store.take_host_loads(), &objects, &before),
        );
        let step = fx.apply_step(prepared);
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
        let closes = step.closes();
        steps.push(step);
        estimates.push(estimate);
        if closes {
            return (steps, estimates);
        }
        open = false;
    }
}

/// The stall bound of §5 (B4, S26) with `T_r` and `T_w` as the advance's
/// charged reads and writes, the sums of what each step's prepare charged
/// (CM Design's ruling on G-140 run 4, 2026-12-11), and `U` given. `T_r` is
/// the reads plus the read-back, which the read limit bounds together
/// (G-140 hardening H1; CM Design, 2026-12-18):
/// `⌈|R_open| / m⌉ + ⌈2·T_r / B_r⌉ + ⌈2·T_w / B_w⌉ + 2·U + 1`, a byte term
/// only with its limit set. Prints each step's charge.
///
/// The callers' `U` counts stored blobs and filter pages over a quarter of
/// the limit. Under H1 a unit of §5 is "larger than a quarter of the limit"
/// when its reads plus read-back pass it, which that count leaves out (a
/// carry unit's key paths and every unit's read-back), so `U` can fall
/// short. The bound then holds by the margin of the `T_r` term, which counts
/// those bytes and each step's declined unit, not by proof (code review
/// h1h2 r2, n2).
fn stall_bound(
    r_open: usize,
    budget: ResourceArchiveStepBudgetV1,
    estimates: &[ResourceArchiveStepEstimateV1],
    oversized: usize,
) -> usize {
    for (index, estimate) in estimates.iter().enumerate() {
        println!(
            "step {index}: charged read {}, read-back {}, write {}, forced {}, declined {}",
            estimate.read_bytes,
            estimate.read_back_bytes,
            estimate.write_bytes,
            estimate.forced,
            estimate.declined_read_bytes
        );
    }
    let read: u64 = estimates
        .iter()
        .map(|estimate| estimate.read_bytes + estimate.read_back_bytes)
        .sum();
    let written: u64 = estimates.iter().map(|estimate| estimate.write_bytes).sum();
    let term = |total: u64, limit: Option<u64>| {
        limit.map_or(0, |limit| (2 * total).div_ceil(limit) as usize)
    };
    r_open.div_ceil(budget.max_records as usize)
        + term(read, budget.max_read_bytes)
        + term(written, budget.max_write_bytes)
        + 2 * oversized
        + 1
}

/// Steps an open advance until it closes.
fn finish(fx: &mut Fx<CompactedCanwu>) -> Vec<Step> {
    let mut steps = Vec::new();
    loop {
        let step = fx.step(false, None).expect("the advance continues");
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
        let closes = step.closes();
        steps.push(step);
        if closes {
            return steps;
        }
    }
}

/// Provider or host loads, by namespace and id.
type ObjectLoads = BTreeMap<(String, String), u64>;

/// The pre-commit lookup entry, read from the head's index, of each of
/// `keys` the index holds.
fn index_entries(
    fx: &Fx<CompactedCanwu>,
    keys: &[ResourceTerminalRecordKeyV1],
) -> Vec<(ResourceTerminalRecordKeyV1, ResourceArchiveLookupEntryV1)> {
    let root = fx
        .state()
        .archive_head
        .directory_root
        .expect("an archive head");
    let bytes = fx
        .store
        .get(RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE, &root)
        .expect("the head directory");
    let directory: ResourceArchiveIndexDirectoryV1 =
        serde_json::from_slice(&bytes).expect("the head directory decodes");
    let entries = keys
        .iter()
        .filter_map(|key| {
            let digest = resource_archive_lookup_key_digest(key).expect("key digest");
            find_resource_archive_lookup_entry(&fx.store, &directory.lookup_root, &digest)
                .expect("index lookup")
                .map(|entry| (key.clone(), entry))
        })
        .collect();
    fx.store.take_host_loads();
    entries
}

/// `R` of an advance from the cut in force to `target`, in source order
/// (S21: the pre-commit entry's `r`, then `blob_id`, then `ordinal`).
fn carry_set(
    fx: &Fx<CompactedCanwu>,
    pinned: &[ResourceTerminalRecordKeyV1],
    target: u64,
) -> Vec<(ResourceTerminalRecordKeyV1, ResourceArchiveLookupEntryV1)> {
    let horizon = fx.horizon().expect("horizon");
    let from = horizon.cut_revision();
    let order = |entry: &ResourceArchiveLookupEntryV1| {
        (
            horizon.entry_revision(entry.r),
            entry.blob_id.clone(),
            entry.ordinal,
        )
    };
    let mut range: Vec<_> = index_entries(fx, pinned)
        .into_iter()
        .filter(|(_, entry)| {
            let revision = horizon.entry_revision(entry.r);
            revision >= from && revision < target
        })
        .collect();
    range.sort_by_key(|(_, entry)| order(entry));
    range
}

/// The B4 scenario of test 17. Advance `k − 1` (the first cutting advance)
/// carries 16,384 pinned records archived at day 1 into one commit, revision
/// `h`, which also selects 85 pinned inputs; the next advance's line passes
/// `h`. Returns the run, the 16,469 pinned keys and `h`.
fn b4_run(seed: u64) -> (Fx<CompactedCanwu>, Vec<ResourceTerminalRecordKeyV1>, u64) {
    let mut fx = opted(seed);
    let early = many_early(&mut fx, "chunk", MAX_RESOURCE_ARCHIVE_CARRY_RECORDS);
    assert_eq!(early.len(), MAX_RESOURCE_ARCHIVE_CARRY_RECORDS);
    first_line(&mut fx);
    fx.settle_at(days(2 * H_DAYS + 20));
    let inputs: Vec<_> = fx
        .allocate_batch("chunk:inputs", 85)
        .into_iter()
        .map(ResourceTerminalRecordKeyV1::Outcome)
        .collect();
    assert_eq!(inputs.len(), 85, "85 pinned inputs");
    let pinned: Vec<_> = early.iter().chain(&inputs).cloned().collect();
    fx.set_pins(
        &pinned
            .iter()
            .map(|record| pin(record, "project"))
            .collect::<Vec<_>>(),
    );
    let line = fx.horizon().expect("horizon").line_revision();
    let steps = fx.advance(None);
    let first = steps.first().expect("advance k − 1 opens");
    assert_eq!(
        first.prepared.carried.iter().collect::<BTreeSet<_>>(),
        early.iter().collect::<BTreeSet<_>>(),
        "advance k − 1 carries the 16,384 early records in its first commit"
    );
    let selected: BTreeSet<_> = first.prepared.selected.iter().collect();
    assert!(
        inputs.iter().all(|input| selected.contains(input)),
        "the same commit selects the 85 inputs"
    );
    let h = first.receipt.revision.expect("a horizon commit's revision");
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), line);
    fx.prune_all();
    filler(&mut fx, days(2 * H_DAYS + 40));
    fx.settle_at(days(3 * H_DAYS + 30));
    fx.advance(None);
    let horizon = fx.horizon().expect("horizon");
    assert!(horizon.cut_revision() <= h, "advance k does not cut past h");
    assert!(
        horizon.line_revision() > h,
        "the line of advance k passes h, so h + 1 is a legal cut"
    );
    fx.prune_all();
    filler(&mut fx, days(3 * H_DAYS + 40));
    fx.settle_at(days(3 * H_DAYS + 60));
    (fx, pinned, h)
}

/// The source blobs of `entries`.
fn blobs_of<'a>(
    entries: impl IntoIterator<Item = &'a (ResourceTerminalRecordKeyV1, ResourceArchiveLookupEntryV1)>,
) -> BTreeSet<String> {
    entries
        .into_iter()
        .map(|(_, entry)| entry.blob_id.clone())
        .collect()
}

/// Asserts that each of `blobs` was loaded exactly once in `loads`.
fn read_once(loads: &ObjectLoads, blobs: &BTreeSet<String>, when: &str) {
    for blob in blobs {
        assert_eq!(
            loads.get(&(RESOURCE_ARCHIVE_BLOB_NAMESPACE.to_owned(), blob.clone())),
            Some(&1),
            "source blob {blob} is read once at {when}"
        );
    }
}

/// Test 17 (B4, S14, S21, S26). Revision `h` holds 16,469 pinned records,
/// more than one commit carries, and the advance `j` opens at the smallest
/// cut past it, `h + 1`. `R` is read from the pins and the pre-commit index
/// and sorted in source order. Proves, at the default limits, that chunk 1
/// is the first 16,384 keys of `R` in source order, reads each of its source
/// blobs once at prepare and once at enqueue, does not close and keeps the
/// cut; that an ordinary commit applies between the chunks; that chunk 2 is
/// the rest of `R`, closes and moves the cut to `h + 1`, its keys of
/// revision `h` sharing at most one source blob with chunk 1; that every
/// pinned key is carried and answers `Found` after the sweep; the four
/// between-the-chunks cases; a 2,048-record run in `⌈|R| / 2,048⌉` chunks of
/// `R` in order; a 2,048-record, 2 MiB-read run within the stall bound whose
/// chunks split a source blob only at the record limit; and (in its own test)
/// a blob over the read limit carried whole. A chunker in pin-key or set
/// order, one that re-reads a blob per key, one that ignores
/// `max_read_bytes` or splits a blob below the record limit, or one that
/// closes with keys of `R` left behind fails here.
#[test]
fn a_carry_larger_than_one_commit_is_written_in_chunks() {
    let (mut fx, records, h) = b4_run(1417);
    let target = h + 1;
    let r = carry_set(&fx, &records, target);
    assert!(r.len() >= records.len(), "|R| = {}", r.len());
    let r_keys: Vec<_> = r.iter().map(|(key, _)| key.clone()).collect();
    let pinned: BTreeSet<_> = records.iter().cloned().collect();
    let cut_before = fx.horizon().expect("horizon").cut_revision();
    let mut small = copy_of(&fx);
    let mut bounded = copy_of(&fx);

    // Chunk 1, at the default limits.
    fx.store.take_host_loads();
    let prepared = fx
        .prepare_step(true, Some(target))
        .expect("advance j opens");
    let prepare_loads: ObjectLoads = fx.store.take_host_loads();
    let chunk = MAX_RESOURCE_ARCHIVE_CARRY_RECORDS;
    assert_eq!(
        prepared.carried,
        r_keys[..chunk],
        "chunk 1 is the first 16,384 keys of R in source order"
    );
    let first_blobs = blobs_of(&r[..chunk]);
    read_once(&prepare_loads, &first_blobs, "prepare");
    let mut enqueue_loads = ObjectLoads::new();
    let chunk_one = fx.apply_step_with(prepared, |fx| {
        enqueue_loads = fx.store.take_host_loads();
    });
    assert!(
        chunk_one.applied(),
        "{:?}",
        chunk_one.receipt.horizon_refusal
    );
    read_once(&enqueue_loads, &first_blobs, "enqueue");
    assert!(!chunk_one.closes());
    let horizon = fx.horizon().expect("horizon");
    assert_eq!(horizon.cut_revision(), cut_before, "chunk 1 leaves the cut");
    assert_eq!(
        horizon.advance.as_ref().map(|advance| advance.chunks),
        Some(1)
    );
    assert_eq!(chunk_one.receipt.carry_chunk, Some(1));
    let first_set: BTreeSet<_> = chunk_one.prepared.carried.iter().cloned().collect();

    // Each case between the chunks, in its own copy of the run.
    let left: Vec<_> = r_keys[chunk..].to_vec();
    assert!(left.len() >= 2);
    {
        // A pin dropped between the chunks leaves R; the close still applies.
        let mut copy = copy_of(&fx);
        let dropped = left[0].clone();
        let kept: Vec<_> = copy
            .held_pins()
            .into_iter()
            .filter(|(key, _)| key != &pin_of(&dropped))
            .collect();
        copy.set_pins(&kept);
        let steps = finish(&mut copy);
        assert!(
            steps
                .iter()
                .all(|step| !step.prepared.carried.contains(&dropped))
        );
        assert!(steps.last().is_some_and(Step::closes));
    }
    {
        // Released and taken again on a record still behind the target cut:
        // admission refuses it.
        let mut copy = copy_of(&fx);
        let retaken = left[1].clone();
        let kept: Vec<_> = copy
            .held_pins()
            .into_iter()
            .filter(|(key, _)| key != &pin_of(&retaken))
            .collect();
        copy.set_pins(&kept);
        let at = copy.now() + SimDuration::hours(1);
        copy.request_holding("retaken", std::slice::from_ref(&retaken), "again", at);
        let events = copy.run.all_events().len();
        copy.settle_daily_at(at);
        assert_eq!(
            holding_events(&copy.run.all_events()[events..]),
            vec![("retaken".to_owned(), false)]
        );
    }
    {
        // A new pin on a record chunk 1 carried is admitted: its r is now
        // after the line.
        let mut copy = copy_of(&fx);
        let carried = chunk_one.prepared.carried[0].clone();
        let at = copy.now() + SimDuration::hours(1);
        copy.request_holding("carried", std::slice::from_ref(&carried), "again", at);
        let events = copy.run.all_events().len();
        copy.settle_daily_at(at);
        assert_eq!(
            holding_events(&copy.run.all_events()[events..]),
            vec![("carried".to_owned(), true)]
        );
    }
    {
        // A save, a sweep and a restore between the chunks.
        let mut copy = copy_of(&fx);
        let save = copy.save();
        copy.sweep(&save);
        let restored = save.restore(&copy.store).expect("restores");
        assert!(
            resource_archive_horizon(&restored)
                .expect("query")
                .is_some_and(|horizon| horizon.advance.is_some()),
            "the restored run has the advance open"
        );
        check_resource_archive_restore(&restored, &copy.store, &copy.store.floor())
            .expect("restore check");
        let mut resumed = Fx::new(restored, copy.store.clone());
        resumed.control = copy.control.clone();
        resumed.requests = copy.requests;
        let steps = finish(&mut resumed);
        assert!(steps.last().is_some_and(Step::closes));
    }

    // An ordinary commit between the chunks.
    fx.allocate("chunk:between");
    let between = fx.commit();
    assert!(between.horizon.is_none());
    let chunk_two = finish(&mut fx);
    assert_eq!(
        chunk_two.len(),
        1,
        "the default budget built the filter in step 1"
    );
    let second = &chunk_two[0];
    assert!(second.closes());
    assert_eq!(second.receipt.carry_chunk, Some(2));
    assert_eq!(
        second.prepared.carried,
        r_keys[chunk..],
        "chunk 2 is the rest of R in source order"
    );
    let shared = blobs_of(
        r[chunk..]
            .iter()
            .filter(|(_, entry)| fx.horizon().expect("horizon").entry_revision(entry.r) == h),
    )
    .intersection(&first_blobs)
    .count();
    assert!(
        shared <= 1,
        "chunk 2's keys of revision h share {shared} source blobs with chunk 1"
    );
    let all: BTreeSet<_> = first_set
        .iter()
        .chain(&second.prepared.carried)
        .cloned()
        .collect();
    assert!(pinned.is_subset(&all), "every pinned key is carried");
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), target);
    assert_eq!(second.receipt.dangling_pins, Some(0));

    fx.prune_all();
    let save = fx.save();
    fx.sweep(&save);
    let root = fx.state();
    for record in &records {
        assert!(
            matches!(
                archived_resource_terminal_record(&root, &fx.store, record).expect("lookup"),
                ArchivedRecordV1::Found(_)
            ),
            "{record:?}"
        );
    }

    // A second run with 2,048 records a step.
    small.budget = ResourceArchiveStepBudgetV1 {
        max_records: 2_048,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    let steps = advance_to(&mut small, target);
    let chunks: Vec<_> = steps
        .iter()
        .filter(|step| !step.prepared.carried.is_empty())
        .map(|step| step.prepared.carried.clone())
        .collect();
    assert_eq!(chunks.len(), r.len().div_ceil(2_048), "carry chunks");
    for chunk in &chunks[..chunks.len() - 1] {
        assert_eq!(chunk.len(), 2_048, "every chunk but the last is full");
    }
    assert_eq!(chunks.concat(), r_keys, "the chunks take R in source order");

    // A third with 2,048 records and 2 MiB read a step (S26).
    bounded.budget = ResourceArchiveStepBudgetV1 {
        max_records: 2_048,
        max_read_bytes: Some(TWO_MIB),
        max_write_bytes: None,
    };
    let objects = bounded.store.resource_objects();
    // U counted as every blob and filter page in the store over a quarter
    // of the read limit. That leaves out a carry unit's key paths and every
    // unit's read-back, so it can fall short of §5's units under H1; the
    // bound holds by the margin of the T_r term, not by proof (see
    // `stall_bound`). T_r is what §5 counts: the bytes the advance's steps
    // charged as read (source and leaving blobs, the commit directories,
    // the carried keys' lookup paths, the filter pages the build's inserts
    // read, the opening's lookups) and as read back (G-140 hardening H1),
    // not the stored objects, which leave out every page read again by a
    // later step (CM Design's ruling on G-140 run 4, 2026-12-11).
    let oversized = [
        RESOURCE_ARCHIVE_BLOB_NAMESPACE,
        RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
    ]
    .iter()
    .filter_map(|namespace| objects.get(*namespace))
    .flat_map(|objects| objects.values().map(|bytes| bytes.len() as u64))
    .filter(|size| *size > TWO_MIB / 4)
    .count();
    let (steps, estimates) = advance_charged(&mut bounded, Some(target));
    assert_eq!(
        bounded.horizon().expect("horizon").cut_revision(),
        target,
        "the advance closes at its target"
    );
    let bound = stall_bound(r.len(), bounded.budget, &estimates, oversized);
    assert!(
        steps.len() <= bound,
        "{} steps past the stall bound {bound}",
        steps.len()
    );
    let chunks: Vec<_> = steps
        .iter()
        .filter(|step| !step.prepared.carried.is_empty())
        .map(|step| step.prepared.carried.clone())
        .collect();
    assert_eq!(chunks.concat(), r_keys, "the chunks take R in source order");
    let blob_of: BTreeMap<_, _> = r
        .iter()
        .map(|(key, entry)| (key.clone(), entry.blob_id.clone()))
        .collect();
    let mut chunks_of: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (index, chunk) in chunks.iter().enumerate() {
        for key in chunk {
            chunks_of
                .entry(blob_of[key].clone())
                .or_default()
                .insert(index);
        }
    }
    for (blob, indexes) in &chunks_of {
        if indexes.len() > 1 {
            let indexes: Vec<_> = indexes.iter().copied().collect();
            assert_eq!(indexes.len(), 2, "blob {blob} is split once at most");
            assert_eq!(indexes[1], indexes[0] + 1);
            assert_eq!(
                chunks[indexes[0]].len(),
                2_048,
                "blob {blob} is split only where max_records ends a chunk"
            );
        }
    }
    report_declined(
        "a_carry_larger_than_one_commit_is_written_in_chunks",
        &bounded.store,
    );
}

/// Test 17's fourth run (S26): one source blob larger than the read limit.
/// 32 demands, each naming 256 source accounts with long ids (about 40 KB a
/// record), expire and are archived by one ordinary commit into one blob
/// over 1 MiB; their `Demand` keys are pinned. The first cutting advance,
/// with `max_read_bytes` at the 1 MiB minimum, carries all 32 in its first
/// chunk and reads the blob once at prepare and once at enqueue. A chunker
/// that splits the blob at the read limit, or reads it once per key, fails.
#[test]
fn a_source_blob_over_the_read_limit_is_carried_whole_and_read_once() {
    let mut resource = world(limits(Some(h())));
    let mut accounts = vec![account("source")];
    for index in 0..MAX_DEMAND_SOURCE_ACCOUNTS - 1 {
        let id = account(&format!("wide:{index:03}:{}", "w".repeat(128)));
        resource
            .install_opening_account(ResourceAccount {
                id: id.clone(),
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
            .expect("a wide account");
        accounts.push(id);
    }
    accounts.sort();
    let store = Store::default();
    let mut fx = Fx::new(compact_run(1419, resource, &store), store);
    fx.settle_at(days(1));
    let at = fx.now();
    let mut demands = Vec::new();
    for index in 0..32_u64 {
        let name = format!("wide:{index}");
        let mut demand = expiring_demand(&name, at);
        demand.source_policy = ResourceDemandSourcePolicyV1::ExactAccounts(accounts.clone());
        demands.push(ResourceTerminalRecordKeyV1::Demand(demand.id.clone()));
        let command = resource_command(&ResourceCommandV1 {
            subject: holder(CUSTODIAN),
            request: ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
                operation_key: key(&name),
                demand,
            }),
        })
        .expect("command");
        fx.enqueue_command_ahead(CUSTODIAN, at, command, index);
    }
    fx.settle();
    fx.settle();
    fx.settle_at(days(2));
    let hot: BTreeSet<_> = fx
        .state()
        .terminal_archive_candidates
        .values()
        .cloned()
        .collect();
    assert!(
        demands.iter().all(|demand| hot.contains(demand)),
        "the 32 demands expired"
    );
    fx.commit_all();
    fx.set_pins(
        &demands
            .iter()
            .map(|record| pin(record, "wide"))
            .collect::<Vec<_>>(),
    );
    let blobs = blobs_of(&index_entries(&fx, &demands));
    assert_eq!(
        blobs.len(),
        1,
        "one commit archived the demands in one blob"
    );
    let blob = blobs.into_iter().next().expect("the blob");
    let blob_bytes = fx
        .store
        .get(RESOURCE_ARCHIVE_BLOB_NAMESPACE, &blob)
        .expect("stored")
        .len() as u64;
    assert!(blob_bytes > ONE_MIB, "the blob is {blob_bytes} bytes");

    first_line(&mut fx);
    fx.settle_at(days(2 * H_DAYS + 20));
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: MAX_RESOURCE_ARCHIVE_CARRY_RECORDS as u32,
        max_read_bytes: Some(ONE_MIB),
        max_write_bytes: None,
    };
    let source = BTreeSet::from([blob]);
    fx.store.take_host_loads();
    let prepared = fx.prepare_step(true, None).expect("the advance opens");
    read_once(&fx.store.take_host_loads(), &source, "prepare");
    assert_eq!(
        prepared.carried.iter().collect::<BTreeSet<_>>(),
        demands.iter().collect::<BTreeSet<_>>(),
        "the first chunk carries the whole blob's pinned keys"
    );
    let mut enqueue_loads = ObjectLoads::new();
    let step = fx.apply_step_with(prepared, |fx| {
        enqueue_loads = fx.store.take_host_loads();
    });
    assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
    read_once(&enqueue_loads, &source, "enqueue");
    if !step.closes() {
        finish(&mut fx);
    }
    assert!(fx.horizon().expect("horizon").cut_revision() > 1);
}

// ---------------------------------------------------------------------------
// Tests 27 and 28
// ---------------------------------------------------------------------------

/// A warm run A: a filter of several pages in force, prefilled, and its
/// root read by an earlier boundary.
fn warm_run(seed: u64) -> Fx<CompactedCanwu> {
    let mut fx = opted(seed);
    let names: Vec<String> = (0..400).map(|index| format!("warm:{index}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    behind_the_cut(&mut fx, &refs);
    let root = fx
        .horizon()
        .expect("horizon")
        .filter_root
        .expect("a filter");
    let (pages, _) = filter_tree(&fx.store, Some(&root));
    assert!(pages.len() > 2, "the filter has pages below its root");
    let handle = fx.run.cache_handle().expect("attached");
    let report = prefill_resource_archive_filter_cache(&handle, &root).expect("prefill");
    assert!(report.complete);
    fx.allocate("warm:fresh:0");
    fx
}

/// Filter-page loads at the provider in `loads`, by id.
fn filter_loads(loads: &BTreeMap<(String, String), u64>) -> BTreeMap<String, u64> {
    loads
        .iter()
        .filter(|((namespace, _), _)| namespace == RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE)
        .map(|((_, id), count)| (id.clone(), *count))
        .collect()
}

/// Queues an allocation pass under a fresh key and settles it, returning
/// the boundary's result and the filter-page loads at the provider.
fn fresh_lookup(
    fx: &mut Fx<CompactedCanwu>,
    name: &str,
) -> (Result<(), canwu_api::CanwuError>, BTreeMap<String, u64>) {
    let request = fx.allocation(name);
    fx.enqueue_allocation(&request);
    fx.store.take_provider_loads();
    let at = fx.now();
    let result = fx.try_settle_at(at).map(|_| ());
    (result, filter_loads(&fx.store.take_provider_loads()))
}

fn forged_page(store: &Store, root: &str) -> Vec<u8> {
    let other = store
        .ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE)
        .into_iter()
        .find(|id| id != root)
        .expect("another filter page");
    store
        .get(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &other)
        .expect("stored")
}

/// Test 27 (B9, B10, S24, S27, S28). Proves that the filter cache is per
/// store and never serves a missing or forged root: every boundary that
/// looks up a fresh key loads exactly one filter page (the root) at the
/// provider, on the run, on a fork sharing its cache, and on two forks on
/// two threads; a removed or forged root fails the boundary with
/// `InvalidArchive`; a run restored from a copy of the save reads its own
/// store; a run with no store fails at the head directory (the attachment
/// guard); host lookups never read the cache; the cap holds and is shared
/// with forks; a leaf removed after it was cached is answered from the cache
/// (the accepted case) while a cold restore fails; the strict prefill
/// refuses a damaged store. A cache that serves the root, or one shared
/// across stores, applies a boundary here that must fail.
#[test]
fn the_filter_cache_is_per_store_and_never_serves_a_missing_root() {
    let mut fx = warm_run(1427);
    let root = fx.horizon().expect("horizon").filter_root.expect("filter");
    let (result, loads) = fresh_lookup(&mut fx, "warm:fresh:1");
    result.expect("a warm run applies");
    assert_eq!(
        loads,
        BTreeMap::from([(root.clone(), 1)]),
        "only the root is loaded"
    );

    // Root removed, forged, and back, on A's own store, whose cache is warm:
    // the warm cache must not answer for the root.
    for forged in [false, true] {
        let cached = fx.run.cache_handle().expect("attached").cache().len();
        assert!(cached > 0, "A's cache is warm");
        let original = fx.store.swap(
            RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
            &root,
            forged.then(|| forged_page(&fx.store, &root)),
        );
        let (result, loads) = fresh_lookup(&mut fx, &format!("warm:fresh:missing:{forged}"));
        assert_eq!(
            code_of(result),
            Some(ErrorCode::InvalidArchive),
            "forged: {forged}"
        );
        assert_eq!(
            loads,
            BTreeMap::from([(root.clone(), 1)]),
            "forged: {forged}"
        );
        fx.store
            .swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &root, original);
        let at = fx.now();
        fx.try_settle_at(at)
            .expect("the root is back and the boundary applies");
    }

    // A fork sharing A's store and cache loads its own root; a removed or
    // forged shared root fails it while A's cache stays warm.
    {
        let mut fork = Fx::new(fx.run.fork_run(), fx.store.clone());
        fork.requests = fx.requests;
        take_thread_filter_loads();
        let (result, loads) = fresh_lookup(&mut fork, "warm:fork:0");
        result.expect("the fork applies");
        assert_eq!(loads, BTreeMap::from([(root.clone(), 1)]));
        assert_eq!(take_thread_filter_loads(), 1);
        for forged in [false, true] {
            let cached = fx.run.cache_handle().expect("attached").cache().len();
            assert!(cached > 0, "the shared cache is warm");
            let original = fork.store.swap(
                RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
                &root,
                forged.then(|| forged_page(&fork.store, &root)),
            );
            let (result, loads) = fresh_lookup(&mut fork, &format!("warm:fork:broken:{forged}"));
            assert_eq!(
                code_of(result),
                Some(ErrorCode::InvalidArchive),
                "forged: {forged}"
            );
            assert_eq!(
                loads,
                BTreeMap::from([(root.clone(), 1)]),
                "forged: {forged}"
            );
            fork.store
                .swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &root, original);
            let at = fork.now();
            fork.try_settle_at(at)
                .expect("the root is back and the fork's boundary applies");
            assert!(
                fx.run.cache_handle().expect("attached").cache().len() >= cached,
                "A's cache stays warm"
            );
        }
    }

    // Two forks on two threads, each boundary loading its own root once.
    {
        const ROUNDS: u64 = 8;
        let store = fx.store.clone();
        let mut left = fx.run.fork_run();
        let mut right = fx.run.fork_run();
        let run_rounds = |run: &mut CompactedCanwu, side: &str| -> u64 {
            take_thread_filter_loads();
            for round in 0..ROUNDS {
                let at = run.time();
                let request = ResourceAllocationRequestV1 {
                    operation_key: key(&format!("warm:{side}:{round}")),
                    expected_state_revision: state(&*run).state_revision,
                    at,
                    candidate_limit: 1,
                };
                enqueue_resource_allocation(run, at, &holder(OUTSIDER), &request).expect("enqueue");
                run.settle_request(canwu_api::BoundaryRequest::at(at))
                    .expect("the boundary applies");
            }
            take_thread_filter_loads()
        };
        let (left_loads, right_loads) = std::thread::scope(|scope| {
            let left = scope.spawn(|| run_rounds(&mut left, "left"));
            let right = scope.spawn(|| run_rounds(&mut right, "right"));
            (left.join().expect("left"), right.join().expect("right"))
        });
        assert_eq!(left_loads, ROUNDS);
        assert_eq!(right_loads, ROUNDS);
        drop(store);
    }

    // The cross-run guard: B restored in this process from a copy of A's
    // save reads its own store, although A's cache holds every page.
    let save = fx.save();
    for forged in [false, true] {
        let store = fx.store.deep_copy();
        store.swap(
            RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
            &root,
            forged.then(|| forged_page(&store, &root)),
        );
        let mut b = Fx::new(save.restore(&store).expect("restores"), store);
        let (result, loads) = fresh_lookup(&mut b, "warm:b:0");
        assert_eq!(
            code_of(result),
            Some(ErrorCode::InvalidArchive),
            "forged: {forged}"
        );
        assert_eq!(loads, BTreeMap::from([(root.clone(), 1)]));
    }
    {
        let store = fx.store.deep_copy();
        let mut b = Fx::new(save.restore(&store).expect("restores"), store);
        let (result, _) = fresh_lookup(&mut b, "warm:same");
        result.expect("an intact copy applies");
        let (result, _) = fresh_lookup(&mut fx, "warm:same");
        result.expect("A applies");
        assert_eq!(b.run.state_hash(), fx.run.state_hash());
    }
    // The no-store regression guard: it fails at the head directory,
    // before the filter. It guards the attachment, not the cache.
    {
        let mut b = CompactedCanwu::from_continuation_checkpoint_verified(
            save.checkpoint.clone(),
            &save.hash,
            &plugins(),
        )
        .expect("restores");
        let at = b.time();
        let request = ResourceAllocationRequestV1 {
            operation_key: key("warm:nostore"),
            expected_state_revision: state(&b).state_revision,
            at,
            candidate_limit: 1,
        };
        enqueue_resource_allocation(&mut b, at, &holder(OUTSIDER), &request).expect("enqueue");
        assert!(
            b.settle_request(canwu_api::BoundaryRequest::at(at))
                .is_err()
        );
    }

    // Host lookups never read the cache.
    {
        let store = fx.store.deep_copy();
        for id in store.ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE) {
            if id != root {
                store.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id, None);
            }
        }
        assert!(
            archived_resource_operation_outcome(&fx.state(), &store, &key("warm:never")).is_err(),
            "a host lookup read a page its store lacks"
        );
    }

    // The cap, shared with forks.
    {
        let handle = fx.run.cache_handle().expect("attached");
        fx.run.set_cache_cap(4_096);
        assert!(handle.cache().cached_bytes() <= 4_096);
        let mut fork = fx.run.fork_run();
        fork.set_cache_cap(2_048);
        assert_eq!(handle.cache().cap_bytes(), 2_048);
        assert!(handle.cache().cached_bytes() <= 2_048);
        fx.run
            .set_cache_cap(canwu_api::DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES);
        let report = prefill_resource_archive_filter_cache(&handle, &root).expect("prefill");
        assert!(report.complete);
    }

    // The accepted case (CM Design ruling 2): a leaf removed after A cached
    // it is answered from the cache; a cold restore fails that boundary.
    let save = fx.save();
    let damaged = fx.store.clone();
    let mut removed = BTreeMap::new();
    for id in damaged.ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE) {
        if id != root {
            removed.insert(
                id.clone(),
                damaged.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id, None),
            );
        }
    }
    let (result, _) = fresh_lookup(&mut fx, "warm:accepted");
    result.expect("A answers from its cache");
    {
        let mut cold = Fx::new(save.restore(&damaged).expect("restores"), damaged.clone());
        let (result, _) = fresh_lookup(&mut cold, "warm:accepted");
        assert_eq!(code_of(result), Some(ErrorCode::InvalidArchive));
    }
    // The strict prefill on that damaged store.
    {
        let cold = save.restore(&damaged).expect("restores");
        let handle = cold.cache_handle().expect("attached");
        let refused = prefill_resource_archive_filter_cache(&handle, &root);
        assert_eq!(
            refused.err().map(|error| error.code),
            Some(ErrorCode::InvalidArchive)
        );
        assert!(
            handle.cache().len() <= 1,
            "nothing below a failed page is cached"
        );
    }
    let leaf = removed
        .keys()
        .next()
        .cloned()
        .expect("a page below the root");
    {
        let forged = fx.store.deep_copy();
        for (id, bytes) in &removed {
            forged.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, id, bytes.clone());
        }
        let wrong = forged.get(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &root);
        forged.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &leaf, wrong);
        let cold = save.restore(&forged).expect("restores");
        let handle = cold.cache_handle().expect("attached");
        assert_eq!(
            prefill_resource_archive_filter_cache(&handle, &root)
                .err()
                .map(|error| error.code),
            Some(ErrorCode::InvalidArchive)
        );
    }
    for (id, bytes) in removed {
        damaged.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id, bytes);
    }
    {
        let cold = save.restore(&damaged).expect("restores");
        let handle = cold.cache_handle().expect("attached");
        let report = prefill_resource_archive_filter_cache(&handle, &root).expect("prefill");
        assert!(report.complete);
        let mut capped = save.restore(&damaged).expect("restores");
        capped.set_cache_cap(512);
        let handle = capped.cache_handle().expect("attached");
        let report = prefill_resource_archive_filter_cache(&handle, &root).expect("prefill");
        assert!(!report.complete);
        assert!(handle.cache().cached_bytes() <= 512);
    }
}

/// Test 28's copy (B9). Proves that `gap_g52`'s missing and forged lookup
/// page cases hold unchanged on a run with the opt-in and a warm filter
/// cache: a miss reads one head directory and the lookup path; a missing or
/// forged lookup page fails the boundary instead of admitting the
/// operation, and the queued operation settles once the page is back, since
/// lookup pages are never cached between boundaries (a boundary's scope
/// holds only the pages it read itself, G-142 Step 3). A build that caches
/// lookup pages across boundaries applies the failing boundaries, so it
/// fails.
#[test]
fn gap_g52_lookup_cases_hold_with_the_opt_in_and_a_warm_cache() {
    let mut fx = warm_run(1428);
    let request = fx.allocation("g52:miss");
    fx.enqueue_allocation(&request);
    fx.store.take_provider_loads();
    fx.settle();
    let loads = fx.store.take_provider_loads();
    assert_eq!(
        Store::in_namespace(&loads, RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE),
        1
    );
    let lookups = Store::in_namespace(&loads, RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE);
    assert!((1..=3).contains(&lookups), "{loads:?}");
    assert_eq!(
        Store::in_namespace(&loads, RESOURCE_ARCHIVE_BLOB_NAMESPACE),
        0
    );
    assert!(fx.state().outcomes.contains_key(&request.operation_key));

    let head = fx.state().archive_head.directory_root.expect("head");
    let directory: ResourceArchiveIndexDirectoryV1 = serde_json::from_slice(
        &fx.store
            .get(RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE, &head)
            .expect("head directory"),
    )
    .expect("decodes");
    let lookup_root = directory.lookup_root;
    let guarded = fx.allocation("g52:guarded");
    let original = fx
        .store
        .swap(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, &lookup_root, None);
    fx.enqueue_allocation(&guarded);
    let at = fx.now();
    assert!(fx.try_settle_at(at).is_err());
    fx.store.swap(
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        &lookup_root,
        Some(serde_json::to_vec(&ResourceArchiveLookupPageV1::default()).expect("bytes")),
    );
    assert!(fx.try_settle_at(at).is_err());
    assert!(!fx.state().outcomes.contains_key(&guarded.operation_key));
    fx.store.swap(
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        &lookup_root,
        original,
    );
    fx.try_settle_at(at).expect("the queued operation settles");
    assert!(fx.state().outcomes.contains_key(&guarded.operation_key));
}

// ---------------------------------------------------------------------------
// Test 30
// ---------------------------------------------------------------------------

/// The smallest legal byte budget, with `records` records a step.
fn tight_budget(records: u32) -> ResourceArchiveStepBudgetV1 {
    ResourceArchiveStepBudgetV1 {
        max_records: records,
        max_read_bytes: Some(MIN_RESOURCE_ARCHIVE_STEP_BYTES),
        max_write_bytes: Some(MIN_RESOURCE_ARCHIVE_STEP_BYTES),
    }
}

/// Bytes a step wrote to the namespaces its budget counts: blobs, lookup
/// pages and filter pages that were not stored before it.
fn written_bytes(before: &BTreeMap<String, BTreeMap<String, Vec<u8>>>, store: &Store) -> u64 {
    let after = store.resource_objects();
    [
        RESOURCE_ARCHIVE_BLOB_NAMESPACE,
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
    ]
    .iter()
    .map(|namespace| {
        let old = before.get(*namespace);
        after
            .get(*namespace)
            .into_iter()
            .flatten()
            .filter(|(id, _)| old.is_none_or(|old| !old.contains_key(*id)))
            .map(|(_, bytes)| bytes.len() as u64)
            .sum::<u64>()
    })
    .sum()
}

/// The inputs of test 30, on either handle: `bulk` early records (enough
/// that the leaving range exceeds one step's read budget), `pinned` of them
/// pinned, the first line drawn. Returns the bulk keys and the key of a
/// receipt archived at day 1 (the first batch's last commit's, archived by
/// the second batch), behind the first moving cut.
fn close_in_steps_inputs<H: Host>(
    fx: &mut Fx<H>,
    bulk: usize,
    pinned: usize,
) -> (
    Vec<ResourceTerminalRecordKeyV1>,
    ResourceTerminalRecordKeyV1,
) {
    fx.settle_at(days(1));
    let mut records = Vec::with_capacity(bulk);
    let mut batch = 0;
    let mut day_one_receipt = None;
    while records.len() < bulk {
        let wanted = (bulk - records.len()).min(200);
        let keys = fx.allocate_batch(&format!("steps:{batch}"), wanted);
        records.extend(keys.into_iter().map(ResourceTerminalRecordKeyV1::Outcome));
        fx.commit_all();
        if batch == 0 {
            day_one_receipt = fx
                .state()
                .archive_maintenance_receipts
                .keys()
                .next_back()
                .copied();
        }
        batch += 1;
    }
    assert!(batch >= 2, "a later batch archives the first one's receipt");
    let day_one_receipt = ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(
        day_one_receipt.expect("the first batch's hot receipt"),
    );
    fx.set_pins(
        &records[..pinned]
            .iter()
            .map(|record| pin(record, "project"))
            .collect::<Vec<_>>(),
    );
    first_line(fx);
    fx.settle_at(days(2 * H_DAYS + 20));
    (records, day_one_receipt)
}

/// The namespaces whose reads a step budget counts: every resource archive
/// namespace, the commit directories, membership and temporal pages
/// included (RAH §5, "counts every read"; code review r2, m2).
const BUDGET_NAMESPACES: [&str; 6] = RESOURCE_NAMESPACES;

/// Bytes of the distinct budget-counted objects in `loads`, sized from
/// `objects` (the store before the step).
fn read_bytes(loads: &ObjectLoads, objects: &BTreeMap<String, BTreeMap<String, Vec<u8>>>) -> u64 {
    loads
        .keys()
        .filter(|(namespace, _)| BUDGET_NAMESPACES.contains(&namespace.as_str()))
        .filter_map(|(namespace, id)| objects.get(namespace).and_then(|ids| ids.get(id)))
        .map(|bytes| bytes.len() as u64)
        .sum()
}

/// Bytes of the budget-counted loads in `loads` of objects that were not in
/// `objects` (the store before the step): what a step's enqueue read back
/// of the objects it stored (G-140 hardening H1).
fn read_back_bytes(
    loads: &ObjectLoads,
    objects: &BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    store: &Store,
) -> u64 {
    loads
        .iter()
        .filter(|((namespace, id), _)| {
            BUDGET_NAMESPACES.contains(&namespace.as_str())
                && objects
                    .get(namespace)
                    .is_none_or(|ids| !ids.contains_key(id))
        })
        .map(|((namespace, id), count)| {
            count
                * store
                    .get(namespace, id)
                    .map_or(0, |bytes| bytes.len() as u64)
        })
        .sum()
}

/// The filter keys an advance has built so far: the staged count while one
/// is open, else the filter in force.
fn filter_keys(horizon: &ResourceArchiveHorizonStateV1) -> u64 {
    horizon
        .advance
        .as_ref()
        .map_or(horizon.filter_count, |advance| advance.staged_filter_count)
}

/// One horizon step with the budget's byte checks. Units are carried and
/// selected records (the previous receipt aside), pruned entries and built
/// filter keys. `None` when nothing is due.
/// - Read, on every step (CM Design ruling, G-140 run 4 point 3, (a),
///   2026-12-11): the bytes its prepare read (distinct blobs, lookup and
///   filter pages) and its enqueue read back (G-140 hardening H1, CM
///   Design, 2026-12-18) are at most `limit` plus the one unit it turned
///   down (read to size it, then left). A step that took a unit over the
///   budget (`forced`, the progress rule) may read that unit whole: its
///   bound is what it charged for the units it took, if over `limit`.
/// - Written, unless the step took one unit alone: at most `limit`.
fn budgeted_step(fx: &mut Fx<CompactedCanwu>, open: bool, limit: u64) -> Option<Step> {
    let objects = fx.store.resource_objects();
    let before = fx.horizon().expect("horizon");
    fx.store.take_host_loads();
    let prepared = fx.prepare_step(open, None)?;
    let loads = fx.store.take_host_loads();
    let read = read_bytes(&loads, &objects);
    // What the prepare charged, for the report beside the measure.
    let (_, estimate) = fx
        .state()
        .prepare_resource_archive_horizon_estimated(
            fx.candidate_limit,
            fx.budget,
            open,
            &fx.store,
            fx.now(),
            None,
            &fx.run.pins(),
        )
        .expect("the estimate")
        .expect("the same step");
    check_declined(&estimate, directory_chain(&loads, &objects, &before));
    // The source blobs of the carried keys, from the pre-commit index.
    let carried_blobs = blobs_of(&index_entries(fx, &prepared.carried));
    fx.store.take_host_loads();
    let step = fx.apply_step(prepared);
    assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
    let back = read_back_bytes(&fx.store.take_host_loads(), &objects, &fx.store);
    let written = written_bytes(&objects, &fx.store);
    let after = fx.horizon().expect("horizon");
    let built = filter_keys(&after).saturating_sub(filter_keys(&before));
    let pruned = step
        .prepared
        .horizon
        .as_ref()
        .map_or(0, |horizon| horizon.pruned.len());
    let units = step.prepared.carried.len()
        + step.prepared.selected.len().saturating_sub(1)
        + pruned
        + built as usize;
    println!(
        "step: read {read}, read back {back}, wrote {written} bytes, {units} units (carried {}, \
         selected {}, pruned {pruned}, built {built}); charged read {}, read-back {}, write {}, \
         forced {}, declined {} bytes",
        step.prepared.carried.len(),
        step.prepared.selected.len(),
        estimate.read_bytes,
        estimate.read_back_bytes,
        estimate.write_bytes,
        estimate.forced,
        estimate.declined_read_bytes,
    );
    // The read limit bounds the prepare's reads and the enqueue's
    // read-back together (G-140 hardening H1).
    let taken = estimate.read_bytes + estimate.read_back_bytes - estimate.declined_read_bytes;
    if !estimate.forced {
        assert!(
            taken <= limit,
            "the prepare charged {taken} bytes of units taken past the limit without forcing"
        );
    }
    let allowed = limit.max(taken) + estimate.declined_read_bytes;
    assert!(
        read + back <= allowed,
        "a step of {units} units read {read} and read back {back} bytes, over {allowed} \
         (limit {limit}, declined {})",
        estimate.declined_read_bytes
    );
    // Once a forced step's charge is past the read limit it takes no
    // further unit, the declined peek aside (CM Design, G-140 run 4,
    // readings A and B): its one forced unit is the opening's pin lookups
    // (one unit, not split), one carry blob's keys, one leaving record or
    // one prune leaf, and nothing is selected beyond the receipt.
    if estimate.forced && taken > limit {
        let carried = step.prepared.carried.len();
        let parts = [carried, built as usize, pruned]
            .iter()
            .filter(|count| **count > 0)
            .count();
        assert!(
            parts <= 1
                && carried_blobs.len() <= 1
                && built <= 1
                && pruned <= MAX_RESOURCE_ARCHIVE_LOOKUP_LEAF_ENTRIES
                && step.prepared.selected.len() <= 1,
            "a forced step past the read limit took a further unit: carried {carried} from {} \
             blobs, built {built}, pruned {pruned}, selected {}",
            carried_blobs.len(),
            step.prepared.selected.len()
        );
    }
    if units > 1 {
        assert!(
            written <= limit,
            "a step of {units} units wrote {written} bytes"
        );
    }
    Some(step)
}

/// A restore of the run's save through the checked validation, right now
/// (after F372 drops, before any sweep): the restore check and the exact
/// audit pass.
fn checked_restore(fx: &mut Fx<CompactedCanwu>) {
    let save = fx.save();
    let restored = save.restore(&fx.store).expect("restores");
    check_resource_archive_restore(&restored, &fx.store, &fx.store.floor())
        .expect("the restore check passes");
    audit(&restored, &fx.store).expect("the restored root audits");
}

/// Test 30 (S25, S31, S35, B11-B14), the budgeted run against its oracle.
/// Proves that with a budget small enough for the first cutting advance to
/// take at least six steps:
/// - after every non-closing step every sampled key answers as before the
///   advance opened, and the cut and filter root are unchanged;
/// - every step's written bytes stay within the budget unless it took one
///   unit alone;
/// - the closing step moves the cut and the filter root together, and from
///   it on the sample answers as the oracle (no byte limits, one step)
///   answers, with the same filter root and count (the build is a function
///   of the leaving range);
/// - after the close stale entries answer through the filter, prune steps
///   change no answer, `resource_archive_horizon` shows the pass open and
///   then none, `prepare` with `open: false` then returns `Ok(None)`, and
///   the exact audit (no stale tolerance) passes.
///
/// A build that publishes a partial filter, moves the cut early, or makes
/// the build depend on the batching fails one of these.
#[test]
fn a_close_in_steps_changes_no_answer_until_it_closes() {
    const BULK: usize = 6_000;
    const PINNED: usize = 200;
    let mut fx = opted(1430);
    fx.budget = tight_budget(64);
    let (records, first_receipt) = close_in_steps_inputs(&mut fx, BULK, PINNED);
    let mut oracle = opted(1430);
    close_in_steps_inputs(&mut oracle, BULK, PINNED);
    assert_eq!(
        fx.state().archive_head,
        oracle.state().archive_head,
        "both runs meet the cutting advance with the same head (N34)"
    );
    assert!(
        fx.record_answer(&first_receipt).as_found().is_some(),
        "the day-1 receipt is in the window before the close"
    );
    let window = outcome_key(&format!("filler:{}", days(H_DAYS + 40).as_minutes()));
    let sample: Vec<ResourceTerminalRecordKeyV1> = vec![
        records[0].clone(),
        records[PINNED - 1].clone(),
        records[PINNED].clone(),
        records[BULK / 2].clone(),
        records[BULK - 1].clone(),
        window.clone(),
        first_receipt.clone(),
    ];
    let before = answers(&fx.state(), &fx.store, &sample);
    let horizon = fx.horizon().expect("horizon");
    let (cut_before, root_before) = (horizon.cut_revision(), horizon.filter_root.clone());

    let mut steps = Vec::new();
    let mut after_open = None;
    loop {
        let open = steps.is_empty();
        let step = budgeted_step(&mut fx, open, MIN_RESOURCE_ARCHIVE_STEP_BYTES)
            .expect("the advance steps");
        let closes = step.closes();
        steps.push(step);
        if closes {
            break;
        }
        if after_open.is_none() {
            // A key archived only after the open, by an ordinary commit
            // between the steps: left out of "as before the advance".
            let name = "steps:after-open";
            fx.allocate(name);
            let between = fx.commit();
            assert!(between.horizon.is_none());
            after_open = Some(outcome_key(name));
        }
        assert_eq!(answers(&fx.state(), &fx.store, &sample), before);
        let horizon = fx.horizon().expect("horizon");
        assert_eq!(horizon.cut_revision(), cut_before);
        assert_eq!(horizon.filter_root, root_before);
    }
    assert!(steps.len() >= 6, "the advance took {} steps", steps.len());
    let horizon = fx.horizon().expect("horizon");
    assert_ne!(horizon.cut_revision(), cut_before);
    assert_ne!(horizon.filter_root, root_before);

    // The oracle closes in one step, with the same filter.
    let oracle_steps = oracle.advance(None);
    assert_eq!(oracle_steps.len(), 1);
    let oracle_horizon = oracle.horizon().expect("horizon");
    assert_eq!(oracle_horizon.filter_root, horizon.filter_root);
    assert_eq!(oracle_horizon.filter_count, horizon.filter_count);
    let comparable: Vec<_> = sample
        .iter()
        .filter(|record| {
            !matches!(
                record,
                ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(_)
            )
        })
        .cloned()
        .collect();
    assert_eq!(
        answers(&fx.state(), &fx.store, &comparable),
        answers(&oracle.state(), &oracle.store, &comparable)
    );
    // Filtered after the close, carried keys still found, a receipt key
    // behind the cut not in the window.
    assert!(is_filtered(&fx.record_answer(&records[BULK - 1])));
    assert!(matches!(
        fx.record_answer(&records[0]),
        ArchivedRecordV1::Found(_)
    ));
    assert!(matches!(
        fx.record_answer(&window),
        ArchivedRecordV1::Found(_)
    ));
    assert!(is_not_in_window(&fx.record_answer(&first_receipt)));
    let after_open = after_open.expect("the advance took more than one step");
    assert!(fx.record_answer(&after_open).as_found().is_some());

    // S36: a root forged with no pass, or with the pass's cursor past every
    // stale entry, while stale entries remain, fails the audit.
    let pass = fx
        .horizon()
        .expect("horizon")
        .prune
        .expect("the close opens a pass");
    assert_eq!(pass.cursor, None);
    let mut forged = fx.state();
    forged.archive_horizon.as_mut().expect("horizon").prune = None;
    assert!(
        validate_resource_archive_store(&forged, &fx.store).is_err(),
        "a root with stale entries and no pass is refused"
    );
    let mut forged = fx.state();
    forged
        .archive_horizon
        .as_mut()
        .and_then(|horizon| horizon.prune.as_mut())
        .expect("a pass")
        .cursor = Some("f".repeat(64));
    assert!(
        validate_resource_archive_store(&forged, &fx.store).is_err(),
        "a stale entry at or before the pass's cursor is refused"
    );
    validate_resource_archive_store(&fx.state(), &fx.store).expect("the live root audits");
    checked_restore(&mut fx);

    // The host's prune (B14), a checked restore after each step.
    let after_close = answers(&fx.state(), &fx.store, &sample);
    while fx.horizon().expect("horizon").prune.is_some() {
        let step =
            budgeted_step(&mut fx, false, MIN_RESOURCE_ARCHIVE_STEP_BYTES).expect("a prune step");
        assert!(
            step.prepared
                .horizon
                .as_ref()
                .is_some_and(|horizon| horizon.open.is_none())
        );
        assert_eq!(answers(&fx.state(), &fx.store, &sample), after_close);
        checked_restore(&mut fx);
    }
    assert!(fx.prepare_step(false, None).is_none(), "S34");
    audit(&fx.run, &fx.store).expect("canonical deletion: the exact audit passes");

    // Answers through boundaries: a filtered key's duplicate is refused at
    // command admission and at settlement.
    let ResourceTerminalRecordKeyV1::Outcome(filtered) = records[BULK - 1].clone() else {
        panic!("the bulk records are outcomes");
    };
    let at = fx.now();
    let command = resource_command(&ResourceCommandV1 {
        subject: holder(CUSTODIAN),
        request: ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
            operation_key: filtered.clone(),
            expected_state_revision: fx.state().state_revision,
            at,
            candidate_limit: 1,
        }),
    })
    .expect("command");
    fx.enqueue_command(CUSTODIAN, at, command);
    fx.settle();
    let CommandAttemptOutcome::Rejected { error } = fx.last_attempt() else {
        panic!("a filtered key's duplicate was admitted");
    };
    assert_eq!(error.code, ErrorCode::IdempotencyConflict);
    let mut duplicate = fx.allocation("steps:duplicate");
    duplicate.operation_key = filtered.clone();
    fx.enqueue_allocation(&duplicate);
    let events = fx.run.all_events().len();
    fx.settle();
    assert!(
        skips(&fx.run.all_events()[events..]).iter().any(|skip| {
            skip.reason == ResourceIngressSkipReasonV1::OperationKeyTaken
                && skip.operation_key.as_ref() == Some(&filtered)
        }),
        "a filtered key's duplicate is skipped at settlement"
    );
    assert!(!fx.state().outcomes.contains_key(&filtered));
    let save = fx.save();
    fx.sweep(&save);
    let restored = save.restore(&fx.store).expect("restores");
    check_resource_archive_restore(&restored, &fx.store, &fx.store.floor()).expect("check");
    audit(&restored, &fx.store).expect("the restored root audits");
    report_declined(
        "a_close_in_steps_changes_no_answer_until_it_closes",
        &fx.store,
    );
}

/// Test 30, a run whose byte limits bind (r1b R5; S25). With 16,384 records
/// a step, so the record limit never binds, and 1 MiB read and written:
/// 6,000 pinned keys of 8,000 early records are carried in more than one
/// chunk (the write limit splits the carry) and the filter is built in more
/// than one step (the read limit splits the build); every step's read and
/// written bytes, built filter keys and pruned entries counted as units,
/// stay within the limits unless it took one unit alone; the prune that
/// follows keeps them too; the swept root audits. A prepare that ignores a
/// byte limit, or charges a part of the step to no limit, fails here.
#[test]
fn a_close_in_steps_keeps_each_step_within_byte_limits_that_bind() {
    let mut fx = opted(1439);
    fx.budget = tight_budget(MAX_RESOURCE_ARCHIVE_CARRY_RECORDS as u32);
    close_in_steps_inputs(&mut fx, 8_000, 6_000);
    let mut steps = vec![budgeted_step(&mut fx, true, ONE_MIB).expect("the advance opens")];
    while !steps.last().is_some_and(Step::closes) {
        steps.push(budgeted_step(&mut fx, false, ONE_MIB).expect("the advance continues"));
    }
    let carrying = steps
        .iter()
        .filter(|step| !step.prepared.carried.is_empty())
        .count();
    let carried: usize = steps.iter().map(|step| step.prepared.carried.len()).sum();
    assert_eq!(carried, 6_000, "every pinned key is carried");
    assert!(
        carrying >= 2,
        "the write limit splits the carry: {carrying} chunks"
    );
    let building = steps
        .iter()
        .filter(|step| {
            step.prepared
                .horizon
                .as_ref()
                .is_some_and(|horizon| horizon.build.is_some())
        })
        .count();
    assert!(
        building >= 2,
        "the read limit splits the build: {building} steps"
    );
    let mut prunes = 0;
    while fx.horizon().expect("horizon").prune.is_some() {
        budgeted_step(&mut fx, false, ONE_MIB).expect("a prune step");
        prunes += 1;
    }
    assert!(prunes >= 1);
    let save = fx.save();
    fx.sweep(&save);
    audit(&fx.run, &fx.store).expect("the swept root audits");
    report_declined(
        "a_close_in_steps_keeps_each_step_within_byte_limits_that_bind",
        &fx.store,
    );
}

/// Test 30, `selected` with `n` = 4,096 (S30). With 4,096 hot candidates
/// queued before the open, a candidate limit of 4,096 and the smallest
/// byte budget, the advance still closes within the stall bound of §5
/// (`T_r` and `T_w` as the bytes the steps charged as read and written, as
/// §5 counts them, CM Design's ruling on G-140 run 4; `U` counted as every
/// blob and filter page in the store over a quarter of the limit, which
/// leaves out a unit's key paths and read-back under H1, so the bound holds
/// by the `T_r` term's margin, not by proof; here `max_records` 64 limits
/// each carry step before the byte limits do).
///
/// The bound alone cannot catch a prepare that fills `selected` before the
/// advance's units (code review r2, m5): the summed charges grow with the
/// extra steps, so the bound grows about twice as fast as the count. The
/// test checks the order directly instead: a step that does not close
/// selects hot candidates beyond the receipt only once the advance has no
/// unit left that the budget let it take, that is, when the carry stopped
/// at `max_records` and the build is done. A prepare that selects first
/// fails that check in its first step.
#[test]
fn a_close_in_steps_with_4096_selected_closes_within_the_bound() {
    let mut resource_limits = limits(Some(h()));
    // The root must hold more than 4,096 hot candidates (admission defers an
    // operation past `max_archive_candidates`), while the commit's own
    // candidate limit below stays 4,096. The limits require room for a
    // receipt per candidate.
    resource_limits.max_archive_candidates = 8_192;
    resource_limits.max_archive_maintenance_receipts = 8_192;
    let store = Store::default();
    let mut fx = Fx::new(compact_run(1440, world(resource_limits), &store), store);
    fx.budget = tight_budget(64);
    let (records, _) = close_in_steps_inputs(&mut fx, 3_000, 150);
    for batch in 0..16 {
        fx.allocate_batch(&format!("s30:{batch}"), 256);
    }
    assert!(fx.state().terminal_archive_candidates.len() > 4_096);
    fx.candidate_limit = 4_096;
    let pinned: usize = 150;
    let objects = fx.store.resource_objects();
    let oversized = [
        RESOURCE_ARCHIVE_BLOB_NAMESPACE,
        RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
    ]
    .iter()
    .filter_map(|namespace| objects.get(*namespace))
    .flat_map(|objects| objects.values().map(|bytes| bytes.len() as u64))
    .filter(|size| *size > MIN_RESOURCE_ARCHIVE_STEP_BYTES / 4)
    .count();
    let (steps, estimates) = advance_charged(&mut fx, None);
    let bound = stall_bound(pinned, fx.budget, &estimates, oversized);
    // `selected` fills last (S30, part 5 of the prepare). At 64 records a
    // step the carry's record limit binds far below the 1 MiB write limit,
    // so a carry chunk ends at `max_records` or at the end of `R`; a step
    // that ran out of budget turned a unit down and reads nothing more.
    let end =
        ResourceArchiveSourcePositionV1::first_of(fx.horizon().expect("horizon").cut_revision());
    let mut built = false;
    for (index, step) in steps.iter().enumerate() {
        if let Some(build) = step
            .prepared
            .horizon
            .as_ref()
            .and_then(|horizon| horizon.build.as_ref())
        {
            built |= build.to == end;
        }
        if !step.closes() && step.prepared.selected.len() > 1 {
            assert!(
                built && step.prepared.carried.len() == 64,
                "step {index} selected {} records while advance units were left (carried {}, \
                 build done {built})",
                step.prepared.selected.len(),
                step.prepared.carried.len()
            );
        }
    }
    assert!(
        steps.len() <= bound,
        "{} steps past the stall bound {bound}",
        steps.len()
    );
    let carried: BTreeSet<_> = steps
        .iter()
        .flat_map(|step| step.prepared.carried.iter().cloned())
        .collect();
    assert_eq!(
        carried,
        records[..pinned].iter().cloned().collect::<BTreeSet<_>>(),
        "the advance carried every pin"
    );
    assert!(
        steps
            .iter()
            .all(|step| step.prepared.selected.len() <= 4_096)
    );
    report_declined(
        "a_close_in_steps_with_4096_selected_closes_within_the_bound",
        &fx.store,
    );
}

/// The key-digest prefix the drop-cancel test builds its pages under.
const FOLD_PREFIX: &str = "c3f";

/// `count` operation names, not in `taken`, whose `Outcome` key digests lie
/// under [`FOLD_PREFIX`] with the next nibble `nibble` (or, with `!same`,
/// any nibble but it), found by trying `<tag>:<n>` in order.
fn names_under(
    tag: &str,
    nibble: Option<(char, bool)>,
    count: usize,
    taken: &BTreeSet<String>,
) -> Vec<String> {
    let mut names = Vec::new();
    let mut index = 0_u64;
    while names.len() < count {
        let name = format!("{tag}:{index}");
        index += 1;
        let digest = resource_archive_lookup_key_digest(&outcome_key(&name)).expect("digest");
        let next = digest[FOLD_PREFIX.len()..].chars().next().expect("nibble");
        let fits = digest.starts_with(FOLD_PREFIX)
            && nibble.is_none_or(|(nibble, same)| (next == nibble) == same);
        if fits && !taken.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The head index under `prefix`: the page whose prefix is exactly
/// `prefix`, with its id, if the tree has one, and every key digest under
/// `prefix`.
fn index_under(
    fx: &Fx<CompactedCanwu>,
    prefix: &str,
) -> (
    Option<(String, ResourceArchiveLookupPageV1)>,
    BTreeSet<String>,
) {
    let root = fx
        .state()
        .archive_head
        .directory_root
        .expect("an archive head");
    let directory: ResourceArchiveIndexDirectoryV1 = serde_json::from_slice(
        &fx.store
            .get(RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE, &root)
            .expect("the head directory"),
    )
    .expect("the head directory decodes");
    let page = |id: &str| -> ResourceArchiveLookupPageV1 {
        serde_json::from_slice(
            &fx.store
                .get(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, id)
                .expect("a lookup page"),
        )
        .expect("the lookup page decodes")
    };
    let mut id = directory.lookup_root;
    loop {
        let current = page(&id);
        if current.prefix.len() >= prefix.len() || current.children.is_empty() {
            let mut digests = BTreeSet::new();
            let mut stack = vec![current.clone()];
            while let Some(next) = stack.pop() {
                digests.extend(
                    next.entries
                        .iter()
                        .map(|entry| entry.key_digest.clone())
                        .filter(|digest| digest.starts_with(prefix)),
                );
                stack.extend(next.children.values().map(|child| page(child)));
            }
            let exact = (current.prefix == prefix).then_some((id, current));
            return (exact, digests);
        }
        let nibble = &prefix[current.prefix.len()..=current.prefix.len()];
        match current.children.get(nibble) {
            Some(child) => id.clone_from(child),
            None => return (None, BTreeSet::new()),
        }
    }
}

/// The host's drop cancel (CM Design ruling, G-140 run 4 point 4, (a),
/// 2026-12-11): pages are content-addressed, so a host holding the F372
/// drops of an applied commit must cancel the drop of any page a later
/// applied commit writes again, as
/// [`PreparedResourceArchiveBatchV1::superseded_lookup_pages`] states.
/// Proves, with the reference test host ([`Fx::note_drops`]), that a prune
/// fold supersedes a leaf, a later split writes the same leaf id again while
/// its drop is held, the host cancels the drop, and the month-end drops keep
/// the leaf and the store audits. The negative half applies the same drops
/// without the cancel, as a host that leaves the drop in place would: the
/// live leaf is deleted and the audit fails.
///
/// **Why the sequence is certain (by construction, not by a seed).** The
/// keys are chosen by their digests under the prefix `Q` = [`FOLD_PREFIX`]:
/// one window key `k` whose next nibble is `n`, eight keys behind the cut
/// and, later, eight fresh keys whose next nibble is never `n`. The test
/// asserts at each stage that `Q` holds only these keys. Then, by the index
/// rules (`archive.rs`, `build`, `delete`, `insert`):
/// 1. Before the cut, `Q` holds 9 keys, more than a leaf's 8, so the page at
///    `Q` is interior. Its child at `n` is the leaf `{k}` (id `L`), and every
///    other child is a leaf of keys behind the cut (at most 8 share a
///    nibble).
/// 2. The prune pass's first step to delete keys under `Q` leaves at most 8
///    there, and every child of `Q` is a leaf. So `delete` folds the page:
///    the untouched leaf `L` goes into `replaced` and is not written again
///    by that edit, so it is superseded and the host holds its drop.
/// 3. The fresh keys bring `Q` to 9 keys again. The commit that passes 8
///    rebuilds `Q` canonically (`build`), and its child at `n` is again
///    exactly `{k}` with `k`'s unchanged entry: the same page, so the same
///    content id `L`, written while its drop is held.
#[test]
fn a_held_drop_of_a_page_a_later_split_writes_again_is_cancelled() {
    let mut fx = opted(1473);
    let mut taken = BTreeSet::new();
    // `k`, the window key, fixes the nibble `n` the others avoid.
    let window = names_under("fold:window", None, 1, &taken).remove(0);
    let window_digest = resource_archive_lookup_key_digest(&outcome_key(&window)).expect("digest");
    let nibble = window_digest[FOLD_PREFIX.len()..]
        .chars()
        .next()
        .expect("nibble");
    taken.insert(window.clone());
    let behind = names_under("fold:behind", Some((nibble, false)), 8, &taken);
    taken.extend(behind.iter().cloned());
    let fresh = names_under("fold:fresh", Some((nibble, false)), 8, &taken);
    let digests = |names: &[String]| -> BTreeSet<String> {
        names
            .iter()
            .map(|name| resource_archive_lookup_key_digest(&outcome_key(name)).expect("digest"))
            .collect()
    };

    // Stage 1: eight keys behind the coming cut, then `k` in the window.
    let refs: Vec<&str> = behind.iter().map(String::as_str).collect();
    archive_early(&mut fx, &refs);
    first_line(&mut fx);
    fx.allocate(&window);
    fx.commit();
    fx.commit_all();
    let (page, under) = index_under(&fx, FOLD_PREFIX);
    let mut expected = digests(&behind);
    expected.insert(window_digest.clone());
    assert_eq!(under, expected, "only the test's keys lie under the prefix");
    let (_, page) = page.expect("an interior page at the prefix");
    let leaf = page
        .children
        .get(&nibble.to_string())
        .cloned()
        .expect("the window key's leaf");
    let (_, leaf_page) = index_under(&fx, &format!("{FOLD_PREFIX}{nibble}"))
        .0
        .expect("the leaf at the window key's nibble");
    assert!(leaf_page.children.is_empty());
    assert_eq!(
        leaf_page
            .entries
            .iter()
            .map(|entry| entry.key_digest.clone())
            .collect::<Vec<_>>(),
        vec![window_digest.clone()],
        "the leaf holds the window key alone"
    );

    // Stage 2: the first moving cut and its prune pass fold the page.
    fx.settle_at(days(2 * H_DAYS + 20));
    let line = fx.horizon().expect("horizon").line_revision();
    fx.advance(None);
    assert_eq!(fx.horizon().expect("horizon").cut_revision(), line);
    let superseded: BTreeSet<String> = fx
        .prune_all()
        .iter()
        .flat_map(|step| step.prepared.superseded_lookup_pages.iter().cloned())
        .collect();
    assert!(superseded.contains(&leaf), "the fold superseded the leaf");
    let (_, under) = index_under(&fx, FOLD_PREFIX);
    assert_eq!(
        under,
        BTreeSet::from([window_digest.clone()]),
        "the prune left the window key alone under the prefix"
    );
    let held = |fx: &Fx<CompactedCanwu>| {
        fx.pending_drops
            .get(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE)
            .is_some_and(|pending| pending.contains(&leaf))
    };
    assert!(held(&fx), "the host holds the leaf's drop (no save yet)");
    assert!(
        !marked(
            &fx.run.manifest(&fx.store),
            RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE
        )
        .contains(&leaf),
        "the folded leaf is not live"
    );

    // Stage 3: the fresh keys split the prefix again.
    for name in &fresh {
        fx.allocate(name);
    }
    let mut written_again = false;
    while fx.state().terminal_archive_candidates.len() > 1 {
        let was_held = held(&fx);
        let prepared = fx.commit();
        if prepared.lookup_pages.contains_key(&leaf) {
            assert!(was_held, "the leaf is written again while its drop is held");
            written_again = true;
        }
    }
    assert!(written_again, "the split wrote the leaf's id again");
    let (_, under) = index_under(&fx, FOLD_PREFIX);
    let mut expected = digests(&fresh);
    expected.insert(window_digest.clone());
    assert_eq!(under, expected, "only the test's keys lie under the prefix");
    let live = marked(
        &fx.run.manifest(&fx.store),
        RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
    );
    assert!(live.contains(&leaf), "the leaf written again is live");

    // The host cancelled the drop.
    let pending = fx
        .pending_drops
        .get(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE)
        .cloned()
        .unwrap_or_default();
    assert!(!pending.contains(&leaf), "the drop is cancelled");
    assert!(pending.is_disjoint(&live), "no held drop names a live page");

    // A host that left the drop in place: the same drops, uncancelled.
    let mut leaky = copy_of(&fx);
    leaky
        .pending_drops
        .entry(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned())
        .or_default()
        .insert(leaf.clone());

    // The month-end drops.
    fx.drop_superseded();
    assert!(
        fx.store
            .get(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, &leaf)
            .is_some(),
        "the cancelled page is kept"
    );
    audit(&fx.run, &fx.store).expect("the store audits after the drops");

    leaky.drop_superseded();
    assert!(
        leaky
            .store
            .get(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, &leaf)
            .is_none(),
        "the uncancelled drop deleted the live page"
    );
    assert!(
        audit(&leaky.run, &leaky.store).is_err(),
        "a host that leaves the drop in place loses a live lookup page"
    );
}

/// Test 30, the restores between build steps and the fork mid-build (B11,
/// B13). Proves that a save, a sweep and a restore taken while the build
/// is open restore the build cursor and staged root, pass the restore check
/// (which loads the staged root), and finish the advance; that the F372
/// drops after every step leave a store from which a fresh restore and a
/// strict prefill pass; and that a fork taken mid-build and its parent both
/// finish, with no drop while the other lives. A manifest or restore check
/// that ignores the staged tree fails here.
#[test]
fn a_close_in_steps_restores_between_build_steps() {
    let mut fx = opted(1434);
    fx.budget = tight_budget(1_024);
    close_in_steps_inputs(&mut fx, 6_000, 0);
    let mut step = fx.step(true, None).expect("opens");
    while !step.closes() {
        let advance = fx.horizon().expect("horizon").advance.expect("open");
        if advance.staged_filter_root.is_some() {
            break;
        }
        step = fx.step(false, None).expect("continues");
    }
    assert!(!step.closes(), "the build takes more than one step");
    let advance = fx.horizon().expect("horizon").advance.expect("open");

    // A fork mid-build: both branches finish, sharing the store, with no
    // drop on either while the other lives.
    {
        let mut fork = Fx::new(fx.run.fork_run(), fx.store.clone());
        fork.budget = fx.budget;
        fork.control = fx.control.clone();
        let steps = finish(&mut fork);
        assert!(steps.last().is_some_and(Step::closes));
        audit(&fork.run, &fork.store).expect("the fork audits");
    }

    // F372 drops, a save, a sweep, a restore and a strict prefill.
    let mut copy = copy_of(&fx);
    copy.drop_superseded();
    let save = copy.save();
    copy.sweep(&save);
    let restored = save.restore(&copy.store).expect("restores");
    let restored_advance = resource_archive_horizon(&restored)
        .expect("query")
        .and_then(|horizon| horizon.advance)
        .expect("the advance is open");
    assert_eq!(restored_advance.build_cursor, advance.build_cursor);
    assert_eq!(
        restored_advance.staged_filter_root,
        advance.staged_filter_root
    );
    check_resource_archive_restore(&restored, &copy.store, &copy.store.floor())
        .expect("the check loads the staged root");
    let staged = restored_advance.staged_filter_root.clone().expect("staged");
    let handle = restored.cache_handle().expect("attached");
    assert!(
        prefill_resource_archive_filter_cache(&handle, &staged)
            .expect("strict prefill")
            .complete
    );
    let mut resumed = Fx::new(restored, copy.store.clone());
    resumed.budget = copy.budget;
    resumed.control = copy.control.clone();
    resumed.requests = copy.requests;
    let steps = finish(&mut resumed);
    assert!(steps.last().is_some_and(Step::closes));
    resumed.prune_all();
    resumed.drop_superseded();
    let save = resumed.save();
    resumed.sweep(&save);
    let again = save
        .restore(&resumed.store)
        .expect("restores after the close");
    check_resource_archive_restore(&again, &resumed.store, &resumed.store.floor())
        .expect("check after the close");
    let root = resource_archive_filter_root(&again)
        .expect("query")
        .expect("a filter");
    assert!(
        prefill_resource_archive_filter_cache(&again.cache_handle().expect("attached"), &root)
            .expect("strict prefill after the close")
            .complete
    );

    // The parent finishes too.
    let steps = finish(&mut fx);
    assert!(steps.last().is_some_and(Step::closes));
}

/// Test 30, the replay copy, on `Canwu`, without F372 drops or sweeps
/// (step A's Q3). Proves that a budgeted advance in many steps replays
/// exactly: the same state hash and boundary head hash. A step whose plan
/// depends on anything the journal does not fix diverges.
#[test]
fn a_close_in_steps_replays_exactly() {
    let mut fx = opted_full(1435);
    fx.budget = tight_budget(64);
    close_in_steps_inputs(&mut fx, 3_000, 150);
    let steps = fx.advance(None);
    assert!(steps.len() >= 3, "{} steps", steps.len());
    fx.prune_all();
    let replayed = replay_resource_from_journal_with_archive_store(
        &plugins(),
        &fx.run.replay_journal(),
        Arc::new(fx.store.clone()),
    )
    .expect("exact replay");
    assert_eq!(replayed.state_hash(), fx.run.state_hash());
    assert_eq!(replayed.head_hash(), fx.run.head_hash());
}

/// Test 30, a closing boundary (B12, revision 8's N29). In the boundary of
/// the second cutting advance's close: a tracked command reusing a key of
/// the old filter is refused at admission (`IdempotencyConflict`, loading
/// the old root), a tracked command reusing a key that leaves at this close
/// is refused at admission from the old index, and an allocation pass
/// reusing that leaving key settles after the close as an
/// `OperationKeyTaken` skip, which only the new filter can answer. The
/// boundary loads the old root once and the new root once. A build whose
/// boundary slot keeps the old root past the close answers the skip from
/// the old filter, where the key is absent, and settles a second outcome.
#[test]
fn a_close_in_steps_a_closing_boundary_reads_the_new_filter() {
    let mut fx = opted(1436);
    archive_early(&mut fx, &["b12:old"]);
    first_line(&mut fx);
    // The leaving key is archived at day 300, between the second line (day
    // 190) and the third (drawn at day 550): the cut of the advance at day
    // 740 passes it.
    fx.settle_at(days(300));
    let leaving = fx.allocate("b12:leaving");
    fx.commit_all();
    first_cut(&mut fx);
    filler(&mut fx, days(3 * H_DAYS + 10));
    fx.advance(None);
    fx.prune_all();
    filler(&mut fx, days(3 * H_DAYS + 40));
    fx.settle_at(days(4 * H_DAYS + 20));
    assert!(
        is_filtered(&fx.outcome_answer(&key("b12:old"))),
        "the old key is behind the cut, in the filter in force"
    );
    assert!(
        fx.outcome_answer(&leaving.operation_key)
            .as_found()
            .is_some(),
        "the leaving key is still in the window"
    );
    // The filter in force in the closing boundary: the root after the
    // second cutting advance, read just before the close is queued.
    let old_root = fx
        .horizon()
        .expect("horizon")
        .filter_root
        .expect("a filter");
    let prepared = fx.prepare_step(true, None).expect("an advance opens");
    assert!(
        prepared
            .horizon
            .as_ref()
            .is_some_and(|horizon| horizon.closes)
    );
    let mut other = fx.allocation("b12:leaving");
    other.candidate_limit = 2;
    let ingress = enqueue_resource_archive(&mut fx.run, &prepared, &fx.store).expect("enqueue");
    fx.enqueue_allocation(&other);
    let at = fx.now();
    let reuse = |name: &str, limit: usize, revision: ResourceRevision| {
        resource_command(&ResourceCommandV1 {
            subject: holder(CUSTODIAN),
            request: ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
                operation_key: key(name),
                expected_state_revision: revision,
                at,
                candidate_limit: limit,
            }),
        })
        .expect("command")
    };
    let revision = fx.state().state_revision;
    fx.enqueue_command_ahead(CUSTODIAN, at, reuse("b12:old", 3, revision), 0);
    fx.enqueue_command_ahead(CUSTODIAN, at, reuse("b12:leaving", 3, revision), 1);
    let attempts = fx.run.attempts().len();
    let events = fx.run.all_events().len();
    fx.store.take_provider_loads();
    fx.settle();
    let loads = filter_loads(&fx.store.take_provider_loads());
    let new_root = fx
        .horizon()
        .expect("horizon")
        .filter_root
        .expect("a filter");
    assert_ne!(new_root, old_root);
    for attempt in &fx.run.attempts()[attempts..] {
        let CommandAttemptOutcome::Rejected { error } = &attempt.outcome else {
            panic!("a reused key was admitted");
        };
        assert_eq!(error.code, ErrorCode::IdempotencyConflict);
    }
    let skipped = skips(&fx.run.all_events()[events..]);
    assert!(
        skipped.iter().any(
            |skip| skip.reason == ResourceIngressSkipReasonV1::OperationKeyTaken
                && skip.operation_key.as_ref() == Some(&leaving.operation_key)
        ),
        "{skipped:?}"
    );
    assert_eq!(loads.get(&old_root), Some(&1), "{loads:?}");
    assert_eq!(loads.get(&new_root), Some(&1), "{loads:?}");
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &ingress).expect("ack");
    fx.settle();
    assert!(!fx.state().outcomes.contains_key(&leaving.operation_key));
    assert!(
        is_filtered(&fx.outcome_answer(&leaving.operation_key)),
        "after the close the leaving key is answered from the new filter"
    );
}

// ---------------------------------------------------------------------------
// Test 1
// ---------------------------------------------------------------------------

/// A 10-unit-or-less demand of the custodian that expires within the hour.
fn expiring_demand(name: &str, at: SimTime) -> ResourceDemand {
    ResourceDemand {
        id: ResourceDemandId::new(format!("fixture:demand:{name}")).expect("demand"),
        revision: ResourceRevision::INITIAL,
        requester: holder(CUSTODIAN),
        source_policy: ResourceDemandSourcePolicyV1::ExactAccounts(vec![account("source")]),
        resource_revision: resource_revision(),
        unit_revision: unit(),
        requested: 1,
        fulfilled: 0,
        minimum_useful: 1,
        partial_fulfillment: PartialFulfillmentPolicy::RejectPartial,
        alternative_group: None,
        due_at: at,
        expires_at: at + SimDuration::hours(1),
        priority: 1,
        tie_break: ResourceTieBreakKey::new(format!("fixture:tie:{name}")).expect("tie"),
        admitted_sequence: 0,
        protected_floor_policy: None,
        protection_override_class: None,
        status: DemandStatus::Open,
        rejection_reason: None,
    }
}

/// Test 1's workload arms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Arm {
    /// About half the archived records `Outcome`s: expiring demands.
    Half,
    /// Every record an `Outcome`, from allocation passes queued together:
    /// one applied and 33 refused for a stale revision a day (a
    /// refused-outcome `b`).
    AllRefused,
    /// Every workload outcome an applied allocation that serves a real
    /// demand (CM Design's ruling on r1b R8, option (a)): each pass settles
    /// in its own boundary and reserves one unit of the source account
    /// against the one demand due by then, writing a reservation and an
    /// allocation leg its outcome cites. `passes` a day: 16 (CM Design's
    /// ×3 planning rate, about 2,400 records a month) binds the 6 % line;
    /// 5 (CM's measured rate, about 800 a month) is an information row.
    AllApplied { passes: i64 },
}

impl Arm {
    fn name(self) -> String {
        match self {
            Self::Half => "half".to_owned(),
            Self::AllRefused => "all (refused outcomes)".to_owned(),
            Self::AllApplied { passes } => format!("all (applied, {passes} a day)"),
        }
    }
}

/// One day of test 1's workload, then the day's commits:
/// - [`Arm::Half`]: 34 demands submitted by tracked commands (an `Outcome`
///   each, about 1,020 filter keys a month), each expiring within the hour
///   (a `Demand` record each);
/// - [`Arm::AllRefused`]: 34 allocation passes in one boundary (an
///   `Outcome` each, one applied, the others refused);
/// - [`Arm::AllApplied`]: `passes` demands shaped as the half arm's,
///   submitted together and due a minute apart, each living an hour past
///   its due time; then one allocation pass of the custodian for each, in
///   its own boundary at the demand's due time, serving that demand (see
///   [`applied_passes`]).
fn work_day(fx: &mut Fx<CompactedCanwu>, day: i64, arm: Arm) -> Vec<ResourceOperationKey> {
    let at = days(day);
    fx.settle_at(at);
    let keys = if let Arm::AllApplied { passes } = arm {
        applied_passes(fx, day, at, passes)
    } else if arm == Arm::Half {
        let mut keys = Vec::new();
        for index in 0..34_u64 {
            let name = format!("growth:{day}:{index}");
            let operation_key = key(&name);
            keys.push(operation_key.clone());
            let command = resource_command(&ResourceCommandV1 {
                subject: holder(CUSTODIAN),
                request: ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
                    operation_key,
                    demand: expiring_demand(&name, at),
                }),
            })
            .expect("command");
            fx.enqueue_command_ahead(CUSTODIAN, at, command, index);
        }
        fx.settle();
        fx.settle();
        keys
    } else {
        fx.allocate_batch(&format!("growth:{day}"), 34)
    };
    fx.commit_all();
    keys
}

/// The worst mean of `values` over windows of `size` (all of them when
/// there are fewer), as `Σ numerators / Σ denominators`.
fn worst_window(values: &[(f64, f64)], size: usize) -> f64 {
    let size = size.min(values.len()).max(1);
    values
        .windows(size)
        .map(|window| {
            let (top, bottom) = window
                .iter()
                .fold((0.0, 0.0), |(top, bottom), (t, b)| (top + t, bottom + b));
            if bottom > 0.0 { top / bottom } else { 0.0 }
        })
        .fold(0.0, f64::max)
}

/// The crate's own filter code on a sequence of batches, with 64 B a page:
/// `(bytes, keys)` a batch, net and gross.
struct FilterFlow {
    /// The bytes the filter grows by: pages stored that were not, less the
    /// pages the batch replaced, as test 24 counts them (CM Design ruling,
    /// G-140 run 4 point 1, 2026-12-11).
    net: Vec<(f64, f64)>,
    /// Every page the batch writes, whatever it replaced: the copy-on-write
    /// flow. Printed only.
    gross: Vec<(f64, f64)>,
}

/// [`FilterFlow`] for `batches`.
fn filter_flow(batches: &[Vec<String>]) -> FilterFlow {
    let store = Store::default();
    let mut root: Option<String> = None;
    let mut flow = FilterFlow {
        net: Vec::with_capacity(batches.len()),
        gross: Vec::with_capacity(batches.len()),
    };
    for batch in batches {
        let extension =
            extend_resource_archive_filter(&store, root.as_deref(), batch).expect("extends");
        let mut gross = 0;
        let mut net = 0_i64;
        for (id, page) in &extension.pages {
            let encoded = serde_json::to_vec(page).expect("encodes");
            let bytes = encoded.len() as u64 + OBJECT_OVERHEAD_BYTES;
            gross += bytes;
            if store
                .swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, id, Some(encoded))
                .is_none()
            {
                net += i64::try_from(bytes).expect("bytes");
            }
        }
        for id in &extension.superseded {
            if let Some(old) = store.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, id, None) {
                net -= i64::try_from(old.len() as u64 + OBJECT_OVERHEAD_BYTES).expect("bytes");
            }
        }
        root = extension.root;
        let keys = extension.added as f64;
        flow.net.push((net as f64, keys));
        flow.gross.push((gross as f64, keys));
    }
    flow
}

/// Encoded `Outcome` filter entries from a fixed seed.
fn seeded_entries(from: u64, count: u64) -> Vec<String> {
    (from..from + count)
        .map(|index| {
            let digest = blake3::hash(format!("g140:test1:{index}").as_bytes()).to_hex();
            format!("{}{}1", &digest[..32], &digest[32..48])
        })
        .collect()
}

/// Test 1, one arm. See the two `#[test]`s below.
/// The applied arm's day: the demands, then one pass for each. Every pass
/// must apply, allocate the unit its demand asks for, and cite the
/// allocation leg it wrote for that demand, so an arm whose passes find
/// nothing fails at its first pass instead of measuring empty outcomes.
fn applied_passes(
    fx: &mut Fx<CompactedCanwu>,
    day: i64,
    at: SimTime,
    passes: i64,
) -> Vec<ResourceOperationKey> {
    let due = |index: i64| at + SimDuration::minutes(index);
    let mut demands = Vec::new();
    for index in 0..passes {
        let name = format!("growth:{day}:{index}:demand");
        let demand = expiring_demand(&name, due(index));
        demands.push(demand.id.clone());
        let command = resource_command(&ResourceCommandV1 {
            subject: holder(CUSTODIAN),
            request: ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
                operation_key: key(&name),
                demand,
            }),
        })
        .expect("command");
        fx.enqueue_command_ahead(CUSTODIAN, at, command, u64::try_from(index).expect("index"));
    }
    fx.settle();
    fx.settle();
    let mut keys = Vec::new();
    for (index, demand) in (0..passes).zip(&demands) {
        let pass_at = due(index);
        fx.settle_at(pass_at);
        let request = ResourceAllocationRequestV1 {
            operation_key: key(&format!("growth:{day}:{index}:pass")),
            expected_state_revision: fx.state().state_revision,
            at: pass_at,
            // Today's demands due by now, all but this one served already.
            candidate_limit: 64,
        };
        enqueue_resource_allocation(&mut fx.run, pass_at, &holder(CUSTODIAN), &request)
            .expect("allocation enqueues");
        fx.settle();
        let state = fx.state();
        let outcome = &state.outcomes[&request.operation_key];
        assert_eq!(
            outcome.status,
            ResourceOperationStatus::Applied,
            "the applied arm's pass {day}:{index} applies: {outcome:?}"
        );
        assert_eq!(
            outcome.quantity, 1,
            "pass {day}:{index} allocates its demand's unit: {outcome:?}"
        );
        let Some(ResourceRecordRefV1::AllocationLeg(leg)) = &outcome.result_ref else {
            panic!("pass {day}:{index} cites no allocation leg: {outcome:?}");
        };
        let leg = &state.allocation_legs[leg];
        assert_eq!(
            (&leg.demand, &leg.operation_key, leg.quantity, leg.status),
            (
                demand,
                &request.operation_key,
                1,
                AllocationLegStatus::Reserved
            ),
            "pass {day}:{index}'s leg serves its demand"
        );
        assert!(
            state.reservations.contains_key(&leg.reservation),
            "pass {day}:{index} holds a reservation"
        );
        keys.push(request.operation_key);
    }
    keys
}

/// What one arm of test 1 measured: its printed line, and every acceptance
/// check it failed (asserted by the caller after every arm has printed).
struct ArmResult {
    line: String,
    failures: Vec<String>,
}

fn growth_arm(seed: u64, arm: Arm, limit: f64) -> ArmResult {
    const MONTHS: i64 = 36;
    let half = arm == Arm::Half;
    let mut fx = opted(seed);
    // The design's step budget: 1,024 records, 8 MiB read, 2 MiB written.
    fx.budget = ResourceArchiveStepBudgetV1::suggested();
    let mut totals: Vec<f64> = Vec::new();
    let mut filter_totals: Vec<f64> = Vec::new();
    let mut records: Vec<f64> = Vec::new();
    let mut filter_keys: Vec<u64> = Vec::new();
    // The gross filter flow, printed beside the net (CM Design ruling,
    // G-140 run 4 point 1): every page stored after the sweep that was not
    // stored last month.
    let mut filter_written: Vec<f64> = Vec::new();
    let mut batches: Vec<Vec<String>> = Vec::new();
    let mut entries_before: BTreeSet<String> = BTreeSet::new();
    let mut filter_ids_before: BTreeSet<String> = BTreeSet::new();
    let mut stored_filter_before: BTreeSet<String> = BTreeSet::new();
    let mut found_pinned: Vec<u64> = Vec::new();
    let mut first_cut_month: Option<usize> = None;
    let mut pinned: Vec<ResourceTerminalRecordKeyV1> = Vec::new();
    let mut archived_before = 0_u64;
    for month in 0..MONTHS {
        let start = month * MONTH_DAYS;
        if month > 0 {
            fx.settle_at(days(start));
            let cut = fx.horizon().map_or(1, |horizon| horizon.cut_revision());
            fx.advance(None);
            fx.prune_all();
            let moved = fx
                .horizon()
                .is_some_and(|horizon| horizon.cut_revision() > cut);
            if moved && first_cut_month.is_none() {
                first_cut_month = Some(usize::try_from(month).expect("month"));
            }
        }
        for day in 0..MONTH_DAYS {
            let keys = work_day(&mut fx, start + day, arm);
            if month == 1 && day == 0 && half {
                // The long project: a fixed set of inputs held from here on.
                pinned = keys
                    .iter()
                    .take(10)
                    .cloned()
                    .map(ResourceTerminalRecordKeyV1::Outcome)
                    .collect();
                fx.set_pins(
                    &pinned
                        .iter()
                        .map(|record| pin(record, "project"))
                        .collect::<Vec<_>>(),
                );
            }
        }
        // The month-end durable save, after the prune pass.
        fx.settle_at(days(start + MONTH_DAYS - 1) + SimDuration::hours(12));
        fx.prune_all();
        assert!(
            fx.horizon().is_none_or(|horizon| horizon.prune.is_none()),
            "no prune pass is open at a month-end save"
        );
        audit(&fx.run, &fx.store).expect("no stale index entry at a month-end save");
        let save = fx.save();
        // The transient (S11, B13): after the drops the lookup namespace is
        // what is marked; the filter namespace is what is marked plus the
        // in-force pages the month's build replaced.
        let manifest = save.manifest.clone();
        assert_eq!(
            fx.store.ids(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE),
            marked(&manifest, RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE),
            "month {month}"
        );
        let filter_marks = marked(&manifest, RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE);
        let unmarked: BTreeSet<String> = fx
            .store
            .ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE)
            .difference(&filter_marks)
            .cloned()
            .collect();
        assert!(
            unmarked.is_subset(&filter_ids_before),
            "month {month}: {unmarked:?}"
        );
        fx.sweep(&save);
        let manifest = fx.run.manifest(&fx.store);
        for namespace in [
            RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
            RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
        ] {
            assert_eq!(
                fx.store.ids(namespace),
                marked(&manifest, namespace),
                "month {month}"
            );
        }

        // Measures.
        totals.push(fx.store.counted_bytes(&RESOURCE_NAMESPACES) as f64);
        filter_totals.push(
            fx.store
                .counted_bytes(&[RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE]) as f64,
        );
        let archived = fx.archived_filter_kinds + fx.archived_other_kinds;
        records.push((archived - archived_before) as f64);
        archived_before = archived;
        let horizon = fx.horizon();
        filter_keys.push(horizon.as_ref().map_or(0, |horizon| horizon.filter_count));
        let root = horizon.and_then(|horizon| horizon.filter_root);
        let (ids, entries) = filter_tree(&fx.store, root.as_deref());
        // The store path's gross flow: the filter pages stored after the
        // sweep that were not stored last month, plus the per-object
        // overhead, with nothing taken off for the pages they replaced.
        let stored_filter = fx.store.ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE);
        filter_written.push(
            stored_filter
                .difference(&stored_filter_before)
                .map(|id| {
                    fx.store
                        .get(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, id)
                        .map_or(0, |bytes| bytes.len() as u64 + OBJECT_OVERHEAD_BYTES)
                        as f64
                })
                .sum(),
        );
        stored_filter_before = stored_filter;
        let new_entries: Vec<String> = entries.difference(&entries_before).cloned().collect();
        if !new_entries.is_empty() {
            batches.push(new_entries);
        }
        entries_before = entries;
        filter_ids_before = ids;
        found_pinned.push(
            pinned
                .iter()
                .filter(|record| matches!(fx.record_answer(record), ArchivedRecordV1::Found(_)))
                .count() as u64,
        );
    }

    let first = first_cut_month.expect("a cut moved within 36 months");
    let growth: Vec<f64> = totals
        .iter()
        .enumerate()
        .map(|(month, total)| total - if month == 0 { 0.0 } else { totals[month - 1] })
        .collect();
    let pre: Vec<f64> = growth[1..first].to_vec();
    let pre_mean = pre.iter().sum::<f64>() / pre.len() as f64;
    let pre_records = records[1..first].iter().sum::<f64>() / pre.len() as f64;
    let b = pre_mean / pre_records;
    let ratios: Vec<f64> = growth[first..]
        .iter()
        .map(|growth| growth / pre_mean)
        .collect();
    let share = fx.archived_filter_kinds as f64
        / (fx.archived_filter_kinds + fx.archived_other_kinds) as f64;
    let worst_month = ratios.iter().copied().fold(f64::MIN, f64::max);
    let twelve: Vec<f64> = ratios
        .windows(12.min(ratios.len()))
        .map(|window| window.iter().sum::<f64>() / window.len() as f64)
        .collect();
    let worst_twelve = twelve.iter().copied().fold(f64::MIN, f64::max);

    // f1 (CM Design ruling, G-140 run 4 point 1, 2026-12-11): the filter's
    // NET growth per cut key, measured after each month's sweep (the filter
    // namespace's stored bytes plus 64 B an object, this month less last),
    // over the keys added; the worst 12-month window. A page kept that
    // should have gone shows here. The gross flow (every page written,
    // most of which the sweep deletes) is printed beside it.
    let filter_growth: Vec<f64> = filter_totals
        .iter()
        .enumerate()
        .map(|(month, total)| {
            total
                - if month == 0 {
                    0.0
                } else {
                    filter_totals[month - 1]
                }
        })
        .collect();
    let keys_in = |month: usize| (filter_keys[month] - filter_keys[month - 1]) as f64;
    let flow: Vec<(f64, f64)> = (first..filter_growth.len())
        .map(|month| (filter_growth[month], keys_in(month)))
        .collect();
    let f1 = worst_window(&flow, 12);
    let gross_flow: Vec<(f64, f64)> = (first..filter_written.len())
        .map(|month| (filter_written[month], keys_in(month)))
        .collect();
    let f1_gross = worst_window(&gross_flow, 12);
    // The guard on the store path: the crate's filter code, net, on the
    // same keys in the same batches.
    let in_memory = worst_window(&filter_flow(&batches).net, 12);
    // rho: the long-run worst over the worst at this test's key count, from
    // the crate's filter code, net (about 1.13); gross printed beside it.
    let keys_a_month = (filter_keys.last().copied().unwrap_or(0) as f64
        / (filter_keys.len() - first) as f64)
        .round()
        .max(1.0) as u64;
    let cumulative = filter_keys.last().copied().unwrap_or(0);
    let mut seeded = Vec::new();
    let mut from = 0;
    while from < 250_000 {
        seeded.push(seeded_entries(from, keys_a_month));
        from += keys_a_month;
    }
    let seeded_flow = filter_flow(&seeded);
    let at_test_batches = usize::try_from(cumulative / keys_a_month)
        .expect("batches")
        .clamp(1, seeded_flow.net.len());
    let ratio =
        |flow: &[(f64, f64)]| worst_window(flow, 12) / worst_window(&flow[..at_test_batches], 12);
    let rho = ratio(&seeded_flow.net);
    let rho_gross = ratio(&seeded_flow.gross);
    let non_filter = (first..growth.len())
        .map(|month| growth[month] - filter_growth[month])
        .sum::<f64>()
        / (growth.len() - first) as f64;
    let extrapolated = (keys_a_month as f64 * f1 * rho + non_filter) / (pre_records * b);
    let delta_p: Vec<i64> = found_pinned
        .windows(2)
        .map(|pair| i64::try_from(pair[1]).unwrap_or(0) - i64::try_from(pair[0]).unwrap_or(0))
        .collect();

    // The last 12 months' mean growth, beside the worst 12-month mean.
    let last_twelve = ratios[ratios.len().saturating_sub(12)..]
        .iter()
        .sum::<f64>()
        / ratios.len().min(12) as f64;
    // A share of the pre-horizon mean growth; over the limit, with the
    // absolute bytes a month beside it.
    let share_of = |ratio: f64| {
        if ratio > limit {
            format!("{ratio:.4} ({:.0} B/month)", ratio * pre_mean)
        } else {
            format!("{ratio:.4}")
        }
    };
    let line = format!(
        "arm {:<28} b {b:>8.1} B/record, {pre_records:>6.0} records/month | worst month {} | \
         first month {} | 12-month mean: worst {}, last {} | extrapolated {} | limit {limit:.2} \
         | f1 net {f1:.1} B/key (in memory {in_memory:.1}), gross {f1_gross:.1} | share \
         {share:.3} | first cut month {first} | rho net {rho:.3}, gross {rho_gross:.3} | dP \
         {delta_p:?}",
        arm.name(),
        share_of(worst_month),
        share_of(ratios[0]),
        share_of(worst_twelve),
        share_of(last_twelve),
        share_of(extrapolated),
    );
    println!("{line}");
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            failures.push(format!("{}: {what}", arm.name()));
        }
    };
    if half {
        check(
            (0.4..=0.6).contains(&share),
            format!("Outcome/Loss share {share}"),
        );
    }
    check(
        ratios[0] <= 0.15,
        format!("the first month after the first cut: {}", ratios[0]),
    );
    check(worst_month <= 0.15, format!("worst month {worst_month}"));
    check(
        worst_twelve <= limit,
        format!("worst 12-month mean {worst_twelve}"),
    );
    check(
        extrapolated <= limit,
        format!("extrapolated {extrapolated}"),
    );
    check(
        (f1 - in_memory).abs() <= 0.03 * f1,
        format!("net f1 {f1} against the filter code's {in_memory}"),
    );
    if half {
        assert!(
            found_pinned[first..].iter().all(|found| *found == 10),
            "every pinned input answers Found after the first cut: {found_pinned:?}"
        );
        assert!(
            delta_p[first..].iter().all(|delta| *delta == 0),
            "dP after the first cut: {delta_p:?}"
        );
    }
    ArmResult { line, failures }
}

/// Test 1, half-outcome arm (B8, S18, S37). Proves CM Design's acceptance
/// line on a store swept monthly behind the horizon, with `Outcome` keys
/// about half the archived records (measured share in `[0.4, 0.6]`): the
/// first month after the first cut and every later month at most 15 % of
/// the pre-horizon mean growth, every 12-month mean and the long-run
/// extrapolation at most 5 %, no stale entry or open pass at any month-end
/// save, the transient marks rule, the store path's filter flow within 3 %
/// of the crate's own filter code on the same keys, and ΔP 0 once the
/// project's inputs are carried. A store that keeps the window's history,
/// prunes late, or marks dead pages grows past these limits, so it fails.
/// The workload is this fixture's: demands that expire and allocation
/// passes; losses, leases, transfers and a production project need fixtures
/// this crate's tests do not have, so the long project is the holder's ten
/// fixed pins.
#[test]
fn the_resource_store_levels_off_past_the_horizon_at_half_outcomes() {
    let result = growth_arm(1401, Arm::Half, 0.05);
    assert!(result.failures.is_empty(), "{:?}", result.failures);
}

/// Test 1, the all-outcome rows (CM Design's rulings on r1b R8, option
/// (a), and on the applied arm's rate, option (a)), each measured at 6 %
/// with 64 B per object:
/// - the applied arm at the ×3 planning rate, 16 passes a day (every pass
///   applied, reserving against a real demand and citing its leg), which
///   binds, since CM's real outcomes are mostly applied allocations: a
///   worst month over 15 % or a 12-month mean or extrapolation over 6 %
///   fails;
/// - the refused-outcome arm (allocation passes queued together), kept and
///   labelled, held to the same line;
/// - the applied arm at CM's measured rate, 5 passes a day, an information
///   row that prints its 12-month means and worst month (with bytes a month
///   beside any figure over 6 %) and fails nothing.
///
/// Every row prints side by side before any check fails. If a binding
/// figure is over 6 % it goes to CM Design; the limit is not relaxed.
#[test]
fn the_resource_store_levels_off_past_the_horizon_at_all_outcomes() {
    let binding = growth_arm(1412, Arm::AllApplied { passes: 16 }, 0.06);
    let refused = growth_arm(1411, Arm::AllRefused, 0.06);
    let information = growth_arm(1413, Arm::AllApplied { passes: 5 }, 0.06);
    println!(
        "test 1, all outcomes, side by side:\n  [binds]       {}\n  [kept]        {}\n  \
         [information] {}\n  information row over its line (not asserted): {:?}",
        binding.line, refused.line, information.line, information.failures
    );
    let failures: Vec<_> = binding.failures.iter().chain(&refused.failures).collect();
    assert!(failures.is_empty(), "{failures:?}");
}

// ---------------------------------------------------------------------------
// The diagnostic lookups (G-140 owed measurements)
// ---------------------------------------------------------------------------

/// The diagnostic lookups the owed measurements time (0.33.0). Proves that
/// `diagnostic_resource_archive_filter_lookup` (the filter walk a
/// boundary's duplicate check makes, through the run's object cache and a
/// scope slot) and `diagnostic_resource_duplicate_check` (the whole archive
/// part of that check) answer as the host's
/// `archived_resource_terminal_record` and `archived_resource_operation_outcome`
/// for keys behind the cut (in the filter) and keys never archived; and that
/// once a lookup has cached its pages, the same lookup again reads no filter
/// page from the store in the same scope, and only the root, once, in a new
/// one. A diagnostic that walked another page source, kept the root
/// elsewhere, or cached nothing, fails.
#[test]
fn the_diagnostic_lookups_answer_as_the_host_and_read_cached_pages_once() {
    let mut fx = opted(1431);
    let names: Vec<String> = (0..400).map(|index| format!("diag:{index}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    behind_the_cut(&mut fx, &refs);
    let root = fx
        .horizon()
        .expect("horizon")
        .filter_root
        .expect("a filter");
    let (pages, _) = filter_tree(&fx.store, Some(&root));
    assert!(pages.len() > 2, "the filter has pages below its root");
    let handle = fx.run.cache_handle().expect("attached");
    let whole = fx.state();
    // Not every allocation of the first day leaves before the first cut, so
    // the present keys are the first, middle and last of those the host
    // answers from behind the horizon.
    let behind: Vec<&str> = refs
        .iter()
        .copied()
        .filter(|name| {
            matches!(
                archived_resource_terminal_record(&whole, &fx.store, &outcome_key(name))
                    .expect("lookup"),
                ArchivedRecordV1::BehindHorizon(_)
            )
        })
        .collect();
    assert!(
        behind.len() >= 3,
        "keys lie behind the cut: {}",
        behind.len()
    );
    let present = [
        behind[0],
        behind[behind.len() / 2],
        behind[behind.len() - 1],
    ];
    let absent = ["diag:never:0", "diag:never:1", "diag:never:2"];
    for (name, in_filter) in present
        .iter()
        .map(|name| (*name, true))
        .chain(absent.iter().map(|name| (*name, false)))
    {
        let record = outcome_key(name);
        let operation_key = key(name);
        let host = archived_resource_terminal_record(&whole, &fx.store, &record).expect("lookup");
        let expected = match host {
            ArchivedRecordV1::BehindHorizon(behind) => Some(behind),
            ArchivedRecordV1::Absent => None,
            ArchivedRecordV1::Found(_) => panic!("{name} is in the window"),
        };
        assert_eq!(expected.is_some(), in_filter, "{name}");

        let scope = ResourceArchiveDiagnosticScope::new(&handle);
        let walked = diagnostic_resource_archive_filter_lookup(&scope, &root, &record)
            .expect("diagnostic walk");
        assert_eq!(walked.answer, expected, "{name}");
        assert!(
            walked.filter_pages_read >= 1,
            "{name}: a new scope reads its root through the provider"
        );
        let checked = diagnostic_resource_duplicate_check(&scope, &whole, &operation_key)
            .expect("diagnostic duplicate check");
        assert_eq!(
            checked.answer,
            archived_resource_operation_outcome(&whole, &fx.store, &operation_key)
                .expect("host outcome lookup"),
            "{name}"
        );
        assert!(checked.objects_read > 0, "{name}: the window is read");
        assert_eq!(
            checked.filter_pages_read, 0,
            "{name}: the same scope reads no filter page again"
        );
        let again = diagnostic_resource_archive_filter_lookup(&scope, &root, &record)
            .expect("diagnostic walk");
        assert_eq!(again.answer, walked.answer, "{name}");
        assert_eq!(again.filter_pages_read, 0, "{name}: every page is cached");
        let next = ResourceArchiveDiagnosticScope::new(&handle);
        let fresh = diagnostic_resource_archive_filter_lookup(&next, &root, &record)
            .expect("diagnostic walk");
        assert_eq!(fresh.answer, walked.answer, "{name}");
        assert_eq!(
            fresh.filter_pages_read, 1,
            "{name}: a new scope reads only the root"
        );
    }
}

/// A filter of 400 `scope:<i>` keys behind the cut, its root, the keys the
/// host answers from behind the horizon, and 64 keys never archived.
fn scope_fixture(seed: u64) -> (Fx<CompactedCanwu>, String, Vec<String>, Vec<String>) {
    let mut fx = opted(seed);
    let names: Vec<String> = (0..400).map(|index| format!("scope:{index}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    behind_the_cut(&mut fx, &refs);
    let root = fx
        .horizon()
        .expect("horizon")
        .filter_root
        .expect("a filter");
    let (pages, _) = filter_tree(&fx.store, Some(&root));
    assert!(pages.len() > 2, "the filter has pages below its root");
    let whole = fx.state();
    let behind: Vec<String> = names
        .iter()
        .filter(|name| {
            matches!(
                archived_resource_terminal_record(&whole, &fx.store, &outcome_key(name))
                    .expect("lookup"),
                ArchivedRecordV1::BehindHorizon(_)
            )
        })
        .cloned()
        .collect();
    assert!(
        behind.len() >= 3,
        "keys lie behind the cut: {}",
        behind.len()
    );
    let absent = (0..64)
        .map(|index| format!("scope:never:{index}"))
        .collect();
    (fx, root, behind, absent)
}

/// The host's filter answer of `name`: `Some` behind the horizon, `None`
/// when absent.
fn host_filter_answer(
    fx: &Fx<CompactedCanwu>,
    name: &str,
) -> Option<ResourceArchiveBehindHorizonV1> {
    match archived_resource_terminal_record(&fx.state(), &fx.store, &outcome_key(name))
        .expect("lookup")
    {
        ArchivedRecordV1::BehindHorizon(behind) => Some(behind),
        ArchivedRecordV1::Absent => None,
        ArchivedRecordV1::Found(_) => panic!("{name} is in the window"),
    }
}

// W1: a scope's held filter tree answers as the host does, whether the
// tree has room or is full from the start (cap 0) or after one page.
#[test]
fn a_scope_held_filter_tree_answers_as_the_host_full_or_not() {
    let (fx, root, behind, absent) = scope_fixture(1432);
    let handle = fx.run.cache_handle().expect("attached");
    let names: Vec<&String> = behind.iter().chain(absent.iter()).collect();
    for caps in [
        ResourceArchiveScopeCapsV1::default(),
        // The filter walk never reads the window: only the tree's cap
        // matters here.
        ResourceArchiveScopeCapsV1 {
            filter_pages: 0,
            ..ResourceArchiveScopeCapsV1::default()
        },
        ResourceArchiveScopeCapsV1 {
            filter_pages: 1,
            ..ResourceArchiveScopeCapsV1::default()
        },
    ] {
        let scope = ResourceArchiveDiagnosticScope::new(&handle);
        // Twice through in one scope: the second pass walks held pages.
        for round in 0..2 {
            for name in &names {
                let walked = diagnostic_resource_archive_filter_lookup_capped(
                    &scope,
                    &root,
                    &outcome_key(name),
                    caps,
                )
                .expect("diagnostic walk");
                assert_eq!(
                    walked.answer,
                    host_filter_answer(&fx, name),
                    "{name}, {caps:?}, round {round}"
                );
                assert!(
                    walked.scope_filter_pages_held <= caps.filter_pages,
                    "{name}, {caps:?}: the tree stays under its cap"
                );
            }
        }
    }
}

// W1: once a walk's path is held, a second walk of the same key in the
// same scope touches the shared cache only for its leaf, and reads nothing
// from the store.
#[test]
fn a_second_walk_in_one_scope_touches_the_shared_cache_only_for_its_leaf() {
    let (fx, root, behind, absent) = scope_fixture(1433);
    let handle = fx.run.cache_handle().expect("attached");
    for name in behind.iter().take(8) {
        let scope = ResourceArchiveDiagnosticScope::new(&handle);
        let record = outcome_key(name);
        let first = diagnostic_resource_archive_filter_lookup(&scope, &root, &record)
            .expect("diagnostic walk");
        assert!(first.answer.is_some(), "{name} is in the filter");
        assert_eq!(first.scope_filter_pages_hit, 0, "{name}: a new scope");
        let depth = first.filter_pages_fetched;
        assert!(depth >= 1, "{name}: its leaf lies below the root");
        let again = diagnostic_resource_archive_filter_lookup(&scope, &root, &record)
            .expect("diagnostic walk");
        assert_eq!(again.answer, first.answer, "{name}");
        assert_eq!(again.filter_pages_read, 0, "{name}: no store read");
        assert_eq!(
            again.filter_pages_fetched, 1,
            "{name}: only the leaf comes from the shared cache"
        );
        assert_eq!(
            again.scope_filter_pages_hit,
            depth - 1,
            "{name}: every interior page below the root is held"
        );
    }
    for name in absent.iter().take(8) {
        let scope = ResourceArchiveDiagnosticScope::new(&handle);
        let record = outcome_key(name);
        let first = diagnostic_resource_archive_filter_lookup(&scope, &root, &record)
            .expect("diagnostic walk");
        let again = diagnostic_resource_archive_filter_lookup(&scope, &root, &record)
            .expect("diagnostic walk");
        assert_eq!(again.answer, None, "{name}");
        assert_eq!(first.answer, None, "{name}");
        assert_eq!(again.filter_pages_read, 0, "{name}: no store read");
        assert!(
            again.filter_pages_fetched <= 1,
            "{name}: at most a leaf comes from the shared cache"
        );
        assert_eq!(
            again.scope_filter_pages_hit + again.filter_pages_fetched,
            first.filter_pages_fetched,
            "{name}: the same path"
        );
    }
}

// W1: at the cap, the tree holds no more pages, later walks take the rest
// of their path from the shared cache, and every answer is unchanged.
#[test]
fn at_the_scope_cap_walks_fall_back_and_answer_the_same() {
    let (fx, root, behind, absent) = scope_fixture(1434);
    let handle = fx.run.cache_handle().expect("attached");
    let names: Vec<&String> = behind.iter().chain(absent.iter()).collect();
    let walk = |scope: &ResourceArchiveDiagnosticScope, name: &str, caps| {
        diagnostic_resource_archive_filter_lookup_capped(scope, &root, &outcome_key(name), caps)
            .expect("diagnostic walk")
    };
    // Cap 0: full from the start. The second time through, no page comes
    // from the scope: every walk takes its whole path below the root from
    // the shared cache, as the first time.
    let none = ResourceArchiveScopeCapsV1 {
        filter_pages: 0,
        ..ResourceArchiveScopeCapsV1::default()
    };
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    let first: Vec<_> = names.iter().map(|name| walk(&scope, name, none)).collect();
    for (name, first) in names.iter().zip(&first) {
        let again = walk(&scope, name, none);
        assert_eq!(again.answer, host_filter_answer(&fx, name), "{name}");
        assert_eq!(again.answer, first.answer, "{name}");
        assert_eq!(again.scope_filter_pages_held, 0, "{name}: nothing held");
        assert_eq!(again.scope_filter_pages_hit, 0, "{name}: nothing held");
        assert_eq!(
            again.filter_pages_fetched, first.filter_pages_fetched,
            "{name}: the whole path from the shared cache"
        );
    }
    // Cap 1: one page held, at most one taken from the scope a walk; the
    // rest of each path from the shared cache.
    let one = ResourceArchiveScopeCapsV1 {
        filter_pages: 1,
        window_pages: 1,
        ..ResourceArchiveScopeCapsV1::default()
    };
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    for round in 0..2 {
        for (name, uncapped) in names.iter().zip(&first) {
            let walked = walk(&scope, name, one);
            assert_eq!(walked.answer, host_filter_answer(&fx, name), "{name}");
            assert!(
                walked.scope_filter_pages_held <= 1,
                "{name}: at most the cap"
            );
            assert!(walked.scope_filter_pages_hit <= 1, "{name}, round {round}");
            assert_eq!(
                walked.scope_filter_pages_hit + walked.filter_pages_fetched,
                uncapped.filter_pages_fetched,
                "{name}: the same path"
            );
        }
    }
    // The duplicate check under the same caps answers as the host.
    let whole = fx.state();
    for name in behind.iter().take(16).chain(absent.iter().take(16)) {
        let checked = diagnostic_resource_duplicate_check_capped(&scope, &whole, &key(name), one)
            .expect("diagnostic duplicate check");
        assert_eq!(
            checked.answer,
            archived_resource_operation_outcome(&whole, &fx.store, &key(name))
                .expect("host outcome lookup"),
            "{name}"
        );
        assert!(
            checked.scope_window_pages_held <= 1,
            "{name}: at most the cap"
        );
    }
}

// G-142 Step 3: a repeat duplicate check in one scope reads no window
// object (the head directory or a lookup page) from the store again, and a
// new key in the same scope does not read the directory again.
#[test]
fn a_repeat_duplicate_check_in_one_scope_reads_no_window_object_again() {
    let (mut fx, _, behind, absent) = scope_fixture(1435);
    // Keys archived after the cut, so in the window: they answer `Found`,
    // from their blob.
    let window: Vec<String> = (0..4)
        .map(|index| format!("scope:window:{index}"))
        .collect();
    for name in &window {
        fx.allocate(name);
    }
    fx.commit();
    fx.commit_all();
    let handle = fx.run.cache_handle().expect("attached");
    let whole = fx.state();
    let found: Vec<String> = window
        .iter()
        .filter(|name| {
            matches!(
                archived_resource_terminal_record(&whole, &fx.store, &outcome_key(name))
                    .expect("lookup"),
                ArchivedRecordV1::Found(_)
            )
        })
        .cloned()
        .collect();
    assert!(
        !found.is_empty(),
        "keys archived after the cut are in the window"
    );
    for (name, in_window) in behind
        .iter()
        .take(4)
        .chain(absent.iter().take(4))
        .map(|name| (name, false))
        .chain(found.iter().map(|name| (name, true)))
    {
        let scope = ResourceArchiveDiagnosticScope::new(&handle);
        let host = archived_resource_operation_outcome(&whole, &fx.store, &key(name))
            .expect("host outcome lookup");
        let first = diagnostic_resource_duplicate_check(&scope, &whole, &key(name))
            .expect("diagnostic duplicate check");
        assert_eq!(first.answer, host, "{name}");
        assert!(
            first.window_objects_read >= 2,
            "{name}: a new scope reads the directory and the index root"
        );
        let again = diagnostic_resource_duplicate_check(&scope, &whole, &key(name))
            .expect("diagnostic duplicate check");
        assert_eq!(again.answer, host, "{name}");
        assert_eq!(
            again.window_objects_read, 0,
            "{name}: every window object is held"
        );
        assert!(again.scope_window_pages_hit >= 1, "{name}");
        assert_eq!(again.filter_pages_read, 0, "{name}");
        // Only a record in the window reads its blob, every time.
        assert_eq!(again.objects_read, u64::from(in_window), "{name}");
    }
    // A new key in a scope that already read the window: the directory is
    // not read again, and of its path only the pages not held are read.
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    diagnostic_resource_duplicate_check(&scope, &whole, &key(&absent[0]))
        .expect("diagnostic duplicate check");
    let next = diagnostic_resource_duplicate_check(&scope, &whole, &key(&absent[1]))
        .expect("diagnostic duplicate check");
    let alone = diagnostic_resource_duplicate_check(
        &ResourceArchiveDiagnosticScope::new(&handle),
        &whole,
        &key(&absent[1]),
    )
    .expect("diagnostic duplicate check");
    assert!(next.scope_window_pages_hit >= 1, "the index root is held");
    assert_eq!(
        next.window_objects_read + next.scope_window_pages_hit + 1,
        alone.window_objects_read,
        "the directory once, and each page of the path once, per scope"
    );
    assert_eq!(next.answer, alone.answer);
    assert_eq!(
        next.answer,
        archived_resource_operation_outcome(&whole, &fx.store, &key(&absent[1]))
            .expect("host outcome lookup")
    );
}

// W1 fix 1, S1: two head directories in one scope. A lookup before an
// archive commit holds the old directory's window; the same scope's lookup
// after the commit reads the new directory, never the old one, so a key the
// commit archived answers `Found`, not `Absent`.
#[test]
fn two_directories_in_one_scope_answer_each_from_its_own_window() {
    let (mut fx, _, _, _) = scope_fixture(1436);
    let handle = fx.run.cache_handle().expect("attached");
    let names: Vec<String> = (0..4).map(|index| format!("scope:later:{index}")).collect();
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    let s1 = fx.state();
    for name in &names {
        let before = diagnostic_resource_duplicate_check(&scope, &s1, &key(name))
            .expect("diagnostic duplicate check");
        assert_eq!(
            before.answer,
            archived_resource_operation_outcome(&s1, &fx.store, &key(name))
                .expect("host outcome lookup"),
            "{name}"
        );
        assert_eq!(before.answer, ArchivedRecordV1::Absent, "{name}");
    }
    for name in &names {
        fx.allocate(name);
    }
    fx.commit();
    fx.commit_all();
    let s2 = fx.state();
    assert_ne!(
        s1.archive_head.directory_root, s2.archive_head.directory_root,
        "the commit made a new head directory"
    );
    let mut found = 0;
    for name in &names {
        let host = archived_resource_operation_outcome(&s2, &fx.store, &key(name))
            .expect("host outcome lookup");
        let after = diagnostic_resource_duplicate_check(&scope, &s2, &key(name))
            .expect("diagnostic duplicate check");
        assert_eq!(after.answer, host, "{name}");
        found += usize::from(matches!(host, ArchivedRecordV1::Found(_)));
    }
    assert!(
        found > 0,
        "the commit archived the keys into the new window"
    );
}

// W1 fix 1, S1 (the close): a lookup before the first moving cut answers
// from the old window; the same scope's lookup after the cut answers from
// the new directory (and the new filter), so keys answer `BehindHorizon`
// where they answered `Found`. Before the first cut there is no filter, so
// this covers the window side only: the scope held no tree that the cut
// could leave stale. A tree is keyed by its root id, so a new root is a new
// tree (`two_directories_in_one_scope_answer_each_from_its_own_window`
// covers the same keying for windows).
#[test]
fn a_cut_in_one_scope_answers_each_side_from_its_own_window() {
    let mut fx = opted(1437);
    let names: Vec<String> = (0..400).map(|index| format!("close:{index}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    archive_early(&mut fx, &refs);
    first_line(&mut fx);
    let handle = fx.run.cache_handle().expect("attached");
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    let s1 = fx.state();
    let before: Vec<_> = names
        .iter()
        .map(|name| {
            let checked = diagnostic_resource_duplicate_check(&scope, &s1, &key(name))
                .expect("diagnostic duplicate check");
            assert_eq!(
                checked.answer,
                archived_resource_operation_outcome(&s1, &fx.store, &key(name))
                    .expect("host outcome lookup"),
                "{name}"
            );
            checked.answer
        })
        .collect();
    first_cut(&mut fx);
    let s2 = fx.state();
    let mut moved = 0;
    for (name, before) in names.iter().zip(&before) {
        let checked = diagnostic_resource_duplicate_check(&scope, &s2, &key(name))
            .expect("diagnostic duplicate check");
        assert_eq!(
            checked.answer,
            archived_resource_operation_outcome(&s2, &fx.store, &key(name))
                .expect("host outcome lookup"),
            "{name}"
        );
        moved += usize::from(
            matches!(before, ArchivedRecordV1::Found(_))
                && matches!(checked.answer, ArchivedRecordV1::BehindHorizon(_)),
        );
    }
    assert!(
        moved > 0,
        "the cut moved keys from the window behind the horizon"
    );
}

// W1 fix 1, S4: a page a scope read from the store is put back in the
// shared cache on its first visit from the scope's tree if the cache lost
// it meanwhile, so a later scope finds it there, as after 0.32.0.
#[test]
fn a_page_read_cold_in_a_scope_is_put_back_on_its_first_held_visit() {
    let (mut fx, root, behind, _) = scope_fixture(1438);
    let handle = fx.run.cache_handle().expect("attached");
    // A key whose path has an interior page below the root.
    let deep = behind
        .iter()
        .find(|name| {
            diagnostic_resource_archive_filter_lookup(
                &ResourceArchiveDiagnosticScope::new(&handle),
                &root,
                &outcome_key(name),
            )
            .expect("diagnostic walk")
            .filter_pages_fetched
                >= 2
        })
        .expect("a key two pages below the root")
        .clone();
    let record = outcome_key(&deep);
    fx.run.set_cache_cap(0);
    fx.run
        .set_cache_cap(canwu_api::DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES);
    assert!(handle.cache().is_empty());
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    let first =
        diagnostic_resource_archive_filter_lookup(&scope, &root, &record).expect("diagnostic walk");
    let depth = first.filter_pages_fetched;
    assert_eq!(
        first.filter_pages_read,
        1 + depth,
        "all cold: the root and the path"
    );
    // The cache loses every page; the scope still holds the interior ones.
    fx.run.set_cache_cap(0);
    fx.run
        .set_cache_cap(canwu_api::DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES);
    assert!(handle.cache().is_empty());
    let again =
        diagnostic_resource_archive_filter_lookup(&scope, &root, &record).expect("diagnostic walk");
    assert_eq!(again.answer, first.answer);
    assert_eq!(again.scope_filter_pages_hit, depth - 1);
    assert_eq!(again.filter_pages_read, 1, "only the leaf, never held");
    // A new scope finds the path in the cache: only its root from the store.
    let next = diagnostic_resource_archive_filter_lookup(
        &ResourceArchiveDiagnosticScope::new(&handle),
        &root,
        &record,
    )
    .expect("diagnostic walk");
    assert_eq!(next.answer, first.answer);
    assert_eq!(
        next.filter_pages_read, 1,
        "the held pages were put back in the cache on their first held visit"
    );
}

// W1 fix 1 (CM Design): a scope at its total byte cap, or with none at
// all, still answers as the host, and never holds more than the cap.
#[test]
fn a_scope_at_its_total_cap_answers_as_the_host() {
    let (fx, root, behind, absent) = scope_fixture(1439);
    let handle = fx.run.cache_handle().expect("attached");
    let whole = fx.state();
    let names: Vec<&String> = behind
        .iter()
        .take(32)
        .chain(absent.iter().take(32))
        .collect();
    for total_bytes in [0, 2_000, 20_000] {
        let caps = ResourceArchiveScopeCapsV1 {
            total_bytes,
            ..ResourceArchiveScopeCapsV1::default()
        };
        let scope = ResourceArchiveDiagnosticScope::new(&handle);
        let mut most = 0;
        let mut window_held = 0;
        for round in 0..2 {
            for name in &names {
                let walked = diagnostic_resource_archive_filter_lookup_capped(
                    &scope,
                    &root,
                    &outcome_key(name),
                    caps,
                )
                .expect("diagnostic walk");
                assert_eq!(walked.answer, host_filter_answer(&fx, name), "{name}");
                let checked =
                    diagnostic_resource_duplicate_check_capped(&scope, &whole, &key(name), caps)
                        .expect("diagnostic duplicate check");
                assert_eq!(
                    checked.answer,
                    archived_resource_operation_outcome(&whole, &fx.store, &key(name))
                        .expect("host outcome lookup"),
                    "{name}, cap {total_bytes}, round {round}"
                );
                assert!(checked.scope_held_bytes <= total_bytes, "{name}");
                // What the holders hold, counted by the holders, against
                // what the budget charged: a holder that skipped the budget
                // fails this. Each lookup page is charged at least 288
                // bytes (224 + a 64-byte id), each filter node 280, a held
                // window's directory 512.
                if checked.scope_window_pages_held > 0 {
                    assert!(
                        checked.scope_held_bytes
                            >= 512
                                + 288 * checked.scope_window_pages_held
                                + 280 * checked.scope_filter_pages_held,
                        "{name}, cap {total_bytes}: {} bytes for {} lookup pages and {} \
                         filter pages",
                        checked.scope_held_bytes,
                        checked.scope_window_pages_held,
                        checked.scope_filter_pages_held
                    );
                }
                assert!(
                    walked.scope_held_bytes >= 280 * walked.scope_filter_pages_held,
                    "{name}, cap {total_bytes}"
                );
                // Exact: the scope has one root and one directory, so the
                // bytes recounted from its tree's links and its window's
                // pages are the budget's, whichever path skipped a charge.
                assert_eq!(
                    scope.held_bytes_recounted(
                        whole
                            .archive_horizon
                            .as_ref()
                            .and_then(|horizon| horizon.filter_root.as_deref()),
                        whole.archive_head.directory_root.as_deref(),
                    ),
                    checked.scope_held_bytes,
                    "{name}, cap {total_bytes}: held vs charged"
                );
                most = most.max(checked.scope_held_bytes);
                window_held = window_held.max(checked.scope_window_pages_held);
                if total_bytes == 0 {
                    assert!(
                        checked.window_objects_read >= 2,
                        "{name}: nothing held, the window is read each time"
                    );
                    if round == 1 {
                        assert_eq!(walked.scope_filter_pages_hit, 0, "{name}: no held page");
                        assert_eq!(checked.scope_filter_pages_hit, 0, "{name}: no held page");
                        assert_eq!(checked.scope_window_pages_hit, 0, "{name}: no held page");
                    }
                }
            }
        }
        if total_bytes == 0 {
            assert_eq!(most, 0);
        } else {
            assert!(most > 0, "cap {total_bytes}: something was held");
        }
        if total_bytes == 20_000 {
            assert!(window_held > 0, "a window held lookup pages");
        }
    }
    // A cap above the default is clamped to it.
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    let checked = diagnostic_resource_duplicate_check_capped(
        &scope,
        &whole,
        &key(&absent[0]),
        ResourceArchiveScopeCapsV1 {
            filter_pages: u64::MAX,
            window_pages: usize::MAX,
            total_bytes: u64::MAX,
        },
    )
    .expect("diagnostic duplicate check");
    assert_eq!(
        checked.scope_caps,
        ResourceArchiveScopeCapsV1::default(),
        "the caps the scope was given"
    );
    let lower = ResourceArchiveScopeCapsV1 {
        filter_pages: 3,
        window_pages: 2,
        total_bytes: 1_000,
    };
    let checked =
        diagnostic_resource_duplicate_check_capped(&scope, &whole, &key(&absent[1]), lower)
            .expect("diagnostic duplicate check");
    assert_eq!(checked.scope_caps, lower, "a cap below the default stays");
}

// W1 fix 1 (CM Design): a boundary that fails after its lookups filled its
// scope leaves nothing held, and the next boundary's scope starts empty and
// reads the head directory again.
#[test]
fn a_failed_boundary_drops_what_its_scope_held() {
    let (mut fx, root, _, absent) = scope_fixture(1440);
    let save = fx.save();
    let damaged = fx.store.deep_copy();
    let mut removed = BTreeMap::new();
    for id in damaged.ids(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE) {
        if id != root {
            removed.insert(
                id.clone(),
                damaged.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id, None),
            );
        }
    }
    // A cold restore: its cache is empty, so a walk below the root fails.
    let mut cold = Fx::new(save.restore(&damaged).expect("restores"), damaged.clone());
    assert_eq!(diagnostic_resource_archive_scope_bytes().live, 0);
    diagnostic_reset_resource_archive_scope_peak();
    for name in absent.iter().take(16) {
        let request = cold.allocation(name);
        cold.enqueue_allocation(&request);
    }
    let at = cold.now();
    assert!(
        cold.try_settle_at(at).is_err(),
        "a walk below the root fails the boundary"
    );
    let failed = diagnostic_resource_archive_scope_bytes();
    assert!(
        failed.peak > 0,
        "the boundary's lookups held window objects before it failed"
    );
    assert_eq!(failed.live, 0, "the failed boundary's scope is dropped");

    for (id, bytes) in removed {
        damaged.swap(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id, bytes);
    }
    diagnostic_reset_resource_archive_scope_peak();
    assert_eq!(
        diagnostic_resource_archive_scope_bytes(),
        ResourceArchiveScopeBytesV1 { live: 0, peak: 0 },
        "nothing on this thread is held between the boundaries"
    );
    cold.store.take_provider_loads();
    cold.try_settle_at(at)
        .expect("the queued operations settle once the pages are back");
    let loads = cold.store.take_provider_loads();
    assert_eq!(
        Store::in_namespace(&loads, RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE),
        1,
        "the next boundary's scope starts empty: it reads the head directory, once for all \
         its lookups"
    );
    let settled = diagnostic_resource_archive_scope_bytes();
    assert!(settled.peak > 0);
    assert_eq!(
        settled.live, 0,
        "the settled boundary's scope is dropped too"
    );
}

// W1 fix 2, S4 (b) exact: with a cache cap low enough that interior pages
// are evicted mid-boundary, a scope that holds its tree leaves the shared
// cache as the 0.32.0 path leaves it (the same walks with the tree off,
// `filter_pages: 0`): the same bytes, entries and interior sweeps. So the
// next boundary reads the same pages from the store after either.
#[test]
fn a_held_tree_leaves_the_cache_as_0_32_0_when_interior_pages_are_evicted() {
    let (mut fx, root, behind, absent) = scope_fixture(1441);
    let handle = fx.run.cache_handle().expect("attached");
    let names: Vec<&String> = behind.iter().chain(absent.iter()).collect();
    let expected: Vec<_> = names
        .iter()
        .map(|name| host_filter_answer(&fx, name))
        .collect();
    let off = ResourceArchiveScopeCapsV1 {
        filter_pages: 0,
        ..ResourceArchiveScopeCapsV1::default()
    };
    // The bytes of every page the walks reach, at the default cap.
    let scope = ResourceArchiveDiagnosticScope::new(&handle);
    for name in &names {
        diagnostic_resource_archive_filter_lookup(&scope, &root, &outcome_key(name))
            .expect("diagnostic walk");
    }
    drop(scope);
    let all = handle.cache().cached_bytes();
    assert!(all > 0, "the walks cached pages");
    // Which of the filter's pages the cache holds (each probe is a `get`,
    // the same in both arms).
    let (ids, _) = filter_tree(&fx.store, Some(&root));
    let cached = |handle: &canwu_api::ArchiveObjectCacheHandle| -> BTreeSet<String> {
        ids.iter()
            .filter(|id| {
                handle
                    .cache()
                    .get(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, id)
                    .is_some()
            })
            .cloned()
            .collect()
    };
    let mut evicted_while_held = false;
    for cap in [all / 2, all / 3, all / 4] {
        let mut arms = Vec::new();
        for caps in [ResourceArchiveScopeCapsV1::default(), off] {
            fx.run.set_cache_cap(0);
            fx.run.set_cache_cap(cap);
            let sweeps = handle.cache().interior_sweeps();
            // One boundary: every key walked twice in one scope, so the
            // second pass visits held pages after the cache evicted.
            let scope = ResourceArchiveDiagnosticScope::new(&handle);
            let (mut read, mut hit) = (0, 0);
            for _ in 0..2 {
                for (name, expected) in names.iter().zip(&expected) {
                    let walked = diagnostic_resource_archive_filter_lookup_capped(
                        &scope,
                        &root,
                        &outcome_key(name),
                        caps,
                    )
                    .expect("diagnostic walk");
                    assert_eq!(&walked.answer, expected, "{name}, cap {cap}");
                    read += walked.filter_pages_read;
                    hit += walked.scope_filter_pages_hit;
                }
            }
            drop(scope);
            let cache = handle.cache();
            let left = (
                cache.cached_bytes(),
                cache.len(),
                cache.interior_sweeps() - sweeps,
            );
            let kept = cached(&handle);
            // The next boundary, the same in both arms (tree off): its
            // store reads show what the cache kept.
            let next = ResourceArchiveDiagnosticScope::new(&handle);
            let mut next_read = 0;
            for name in &names {
                next_read += diagnostic_resource_archive_filter_lookup_capped(
                    &next,
                    &root,
                    &outcome_key(name),
                    off,
                )
                .expect("diagnostic walk")
                .filter_pages_read;
            }
            arms.push((read, hit, left, next_read, kept, cached(&handle)));
        }
        let (held, plain) = (&arms[0], &arms[1]);
        assert_eq!(plain.1, 0, "cap {cap}: the tree off holds nothing");
        assert!(
            held.0 <= plain.0,
            "cap {cap}: the same store reads or fewer"
        );
        assert_eq!(
            held.2, plain.2,
            "cap {cap}: the cache as the 0.32.0 path leaves it"
        );
        assert_eq!(
            held.3, plain.3,
            "cap {cap}: the next boundary reads as after the 0.32.0 path"
        );
        assert_eq!(held.4, plain.4, "cap {cap}: the same pages cached");
        assert_eq!(
            held.5, plain.5,
            "cap {cap}: the same pages cached after the next boundary"
        );
        evicted_while_held |= held.1 > 0 && held.2.2 > 0;
    }
    assert!(
        evicted_while_held,
        "a cap evicted interior pages in a boundary whose scope held pages"
    );
}
