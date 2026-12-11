//! Gap G-136: a host archives decision history through `canwu-api`, on
//! `Canwu` and on `CompactedCanwu`.
//!
//! The host resolves a ticket, prepares an archive of the ticket, its
//! attempts, and its trace, stores the blobs, commits, and steps the
//! boundary. The row's acceptance, one named test each: an archived ticket
//! leaves the live state and loads back equal, and the same holds after a
//! seal, after a restore, and after a `fork`. Each of the last three also
//! seals, saves and restores, or forks while the commit is queued and not yet
//! applied, then settles every copy and shows the archive applies to the
//! same checkpoint hash. A commit behind a decision admitted in the same
//! boundary is a recorded `RejectedStale`, not a failed boundary; preparing
//! again applies, even when the new preparation repeats the rejected token.

use canwu_api::{
    Canwu, CanwuError, CompactedCanwu, DecisionAction, DecisionArchiveBlob,
    DecisionArchiveProvider, DecisionArchiveRecord, DecisionArchiveStore,
    DecisionArchiveStoreOutcome, DecisionAttemptRecord, DecisionAuthority, DecisionContext,
    DecisionControllerBinding, DecisionError, DecisionErrorCode, DecisionEvaluation,
    DecisionHistoryKey, DecisionHistoryLocation, DecisionIngressRequest, DecisionMutation,
    DecisionOption, DecisionPolicy, DecisionRequestId, DecisionTicket, DecisionTicketDraft,
    DecisionTicketId, DecisionTicketState, DecisionTrace, DecisionTraceId, EntityRef, ErrorCode,
    IngressReceipt, MaintenanceDisposition, PreparedDecisionArchive, UtilityProfile,
    WeightedUtilityPolicy,
};
use canwu_decision::decision_history_page_key;
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

const CONTROLLER: &str = "g136-desk";
const TICKET: DecisionTicketId = DecisionTicketId::new(1);
const REGISTER: DecisionRequestId = DecisionRequestId::new(1);
const OPEN: DecisionRequestId = DecisionRequestId::new(2);
const RESOLVE: DecisionRequestId = DecisionRequestId::new(3);
const LATE_DECISION: DecisionRequestId = DecisionRequestId::new(4);

/// The host's content-addressed archive store.
#[derive(Default)]
struct BlobStore(RefCell<BTreeMap<String, DecisionArchiveBlob>>);

impl DecisionArchiveProvider for BlobStore {
    fn load_decision_archive(
        &self,
        locator: &str,
    ) -> Result<Option<DecisionArchiveBlob>, DecisionError> {
        Ok(self.0.borrow().get(locator).cloned())
    }
}

impl DecisionArchiveStore for BlobStore {
    fn store_decision_archive(
        &self,
        blob: &DecisionArchiveBlob,
    ) -> Result<DecisionArchiveStoreOutcome, DecisionError> {
        let locator = blob.content_id()?;
        let mut blobs = self.0.borrow_mut();
        match blobs.get(&locator) {
            Some(existing) if existing == blob => Ok(DecisionArchiveStoreOutcome::AlreadyStored),
            Some(_) => Err(DecisionError::new(
                DecisionErrorCode::InvalidDecision,
                "decision archive locator has conflicting content",
            )),
            None => {
                blobs.insert(locator, blob.clone());
                Ok(DecisionArchiveStoreOutcome::Stored)
            }
        }
    }
}

/// The calls the scenario makes, the same on either handle.
trait Run {
    fn revision_now(&self) -> u64;
    fn checkpoint_hash_now(&self) -> String;
    fn fork_run(&self) -> Self
    where
        Self: Sized;
    fn queue(&mut self, request: DecisionIngressRequest);
    fn drive(&mut self, request_id: DecisionRequestId, policy: &dyn DecisionPolicy);
    /// Settles the next boundary and returns its maintenance dispositions.
    fn settle(&mut self) -> Vec<MaintenanceDisposition>;
    fn ticket(&self, id: DecisionTicketId) -> Option<&DecisionTicket>;
    fn attempt(&self, id: DecisionRequestId) -> Option<&DecisionAttemptRecord>;
    fn trace(&self, id: DecisionTraceId) -> Option<&DecisionTrace>;
    fn location(&self, key: &DecisionHistoryKey) -> DecisionHistoryLocation;
    fn prepare(&self, keys: &[DecisionHistoryKey]) -> Result<PreparedDecisionArchive, CanwuError>;
    fn commit(
        &mut self,
        prepared: &PreparedDecisionArchive,
        provider: &dyn DecisionArchiveProvider,
    ) -> Result<IngressReceipt, CanwuError>;
    fn load(
        &self,
        key: &DecisionHistoryKey,
        provider: &dyn DecisionArchiveProvider,
    ) -> Result<Option<DecisionArchiveRecord>, CanwuError>;
}

macro_rules! impl_run {
    ($handle:ty) => {
        impl Run for $handle {
            fn revision_now(&self) -> u64 {
                self.revision()
            }
            fn checkpoint_hash_now(&self) -> String {
                self.checkpoint_hash().to_owned()
            }
            fn fork_run(&self) -> Self {
                self.fork()
            }
            fn queue(&mut self, request: DecisionIngressRequest) {
                let at = self.time();
                self.enqueue_decision(at, 0, request)
                    .expect("decision ingress should queue");
            }
            fn drive(&mut self, request_id: DecisionRequestId, policy: &dyn DecisionPolicy) {
                let at = self.time();
                let evaluation = self
                    .drive_decision(at, 0, request_id, None, TICKET, policy)
                    .expect("the policy should decide");
                assert!(matches!(evaluation, DecisionEvaluation::Prepared(_)));
            }
            fn settle(&mut self) -> Vec<MaintenanceDisposition> {
                self.step_canonical()
                    .expect("the boundary should settle")
                    .expect("a boundary should be due");
                self.boundaries()
                    .last()
                    .expect("the settled boundary")
                    .maintenance_changes
                    .iter()
                    .map(|change| change.disposition)
                    .collect()
            }
            fn ticket(&self, id: DecisionTicketId) -> Option<&DecisionTicket> {
                self.decision_ticket(id)
            }
            fn attempt(&self, id: DecisionRequestId) -> Option<&DecisionAttemptRecord> {
                self.decision_attempt(id)
            }
            fn trace(&self, id: DecisionTraceId) -> Option<&DecisionTrace> {
                self.decision_trace(id)
            }
            fn location(&self, key: &DecisionHistoryKey) -> DecisionHistoryLocation {
                self.decision_history_location(key)
            }
            fn prepare(
                &self,
                keys: &[DecisionHistoryKey],
            ) -> Result<PreparedDecisionArchive, CanwuError> {
                self.prepare_decision_archive(keys)
            }
            fn commit(
                &mut self,
                prepared: &PreparedDecisionArchive,
                provider: &dyn DecisionArchiveProvider,
            ) -> Result<IngressReceipt, CanwuError> {
                self.commit_decision_archive(prepared, provider)
            }
            fn load(
                &self,
                key: &DecisionHistoryKey,
                provider: &dyn DecisionArchiveProvider,
            ) -> Result<Option<DecisionArchiveRecord>, CanwuError> {
                self.load_decision_history(key, provider)
            }
        }
    };
}

impl_run!(Canwu);
impl_run!(CompactedCanwu);

fn policy() -> WeightedUtilityPolicy {
    WeightedUtilityPolicy::new(
        "g136-utility",
        "1",
        UtilityProfile {
            weights: BTreeMap::from([("calm".to_owned(), 2)]),
        },
    )
}

fn option(id: &str, calm: i64) -> DecisionOption {
    DecisionOption {
        action: DecisionAction::None,
        utility_inputs: BTreeMap::from([("calm".to_owned(), calm)]),
        ..DecisionOption::new(id, id)
    }
}

/// Opens one ticket and resolves it through the utility policy; returns the
/// keys of its history: the ticket, its two attempts, and its trace.
fn resolve_ticket(run: &mut impl Run) -> Vec<DecisionHistoryKey> {
    let commander = Canwu::demo_ids().commander;
    let revision = run.revision_now();
    run.queue(DecisionIngressRequest::new(
        REGISTER,
        revision,
        DecisionMutation::RegisterController {
            controller: DecisionControllerBinding::new(
                CONTROLLER,
                policy().identity,
                DecisionAuthority::Actor { actor: commander },
            ),
        },
    ));
    run.queue(DecisionIngressRequest::new(
        OPEN,
        revision,
        DecisionMutation::Open {
            ticket: DecisionTicketDraft {
                id: TICKET,
                definition: "g136.garrison".to_owned(),
                decision_maker: EntityRef::Person(commander),
                assigned_controller: CONTROLLER.to_owned(),
                summary: "Hold or march the garrison".to_owned(),
                context: DecisionContext::new("g136.garrison.v1", json!({ "season": "winter" })),
                options: vec![option("hold", 5), option("march", -5)],
                deadline: None,
                parent_ticket: None,
                custody_addressed: None,
            },
        },
    ));
    assert!(run.settle().is_empty());
    run.drive(RESOLVE, &policy());
    assert!(run.settle().is_empty());
    let ticket = run.ticket(TICKET).expect("a resolved ticket stays hot");
    let DecisionTicketState::Resolved { trace_id, .. } = ticket.state.clone() else {
        panic!("the policy should resolve the ticket: {:?}", ticket.state);
    };
    vec![
        DecisionHistoryKey::Ticket(TICKET),
        DecisionHistoryKey::Attempt(OPEN),
        DecisionHistoryKey::Attempt(RESOLVE),
        DecisionHistoryKey::Trace(trace_id),
    ]
}

/// What the run holds live for each key, read through the live reads.
fn live_records(run: &impl Run, keys: &[DecisionHistoryKey]) -> Vec<DecisionArchiveRecord> {
    keys.iter()
        .map(|key| match key {
            DecisionHistoryKey::Ticket(id) => DecisionArchiveRecord::Ticket {
                ticket: run.ticket(*id).expect("hot ticket").clone(),
            },
            DecisionHistoryKey::Attempt(id) => DecisionArchiveRecord::Attempt {
                attempt: run.attempt(*id).expect("hot attempt").clone(),
            },
            DecisionHistoryKey::Trace(id) => DecisionArchiveRecord::Trace {
                trace: run.trace(*id).expect("hot trace").clone(),
            },
        })
        .collect()
}

/// Prepares and stores an archive of `keys` and commits it; the commit is
/// queued and the records stay hot until the next boundary.
fn commit_pending(
    run: &mut impl Run,
    keys: &[DecisionHistoryKey],
    store: &BlobStore,
) -> PreparedDecisionArchive {
    let prepared = run.prepare(keys).expect("terminal history should prepare");
    for blob in &prepared.blobs {
        store
            .store_decision_archive(blob)
            .expect("the host should store each blob");
    }
    run.commit(&prepared, store)
        .expect("the stored archive should commit");
    for key in keys {
        assert_eq!(
            run.location(key),
            DecisionHistoryLocation::Hot,
            "{key:?} stays hot until the boundary"
        );
    }
    prepared
}

/// Commits an archive of `keys`, then settles the boundary that decides it;
/// returns that boundary's dispositions.
fn archive(
    run: &mut impl Run,
    keys: &[DecisionHistoryKey],
    store: &BlobStore,
) -> Vec<MaintenanceDisposition> {
    commit_pending(run, keys, store);
    run.settle()
}

/// The records are gone from the live state, located as archived, and load
/// back equal to what was live.
fn assert_archived(
    run: &impl Run,
    keys: &[DecisionHistoryKey],
    live: &[DecisionArchiveRecord],
    store: &BlobStore,
    label: &str,
) {
    for (key, record) in keys.iter().zip(live) {
        let gone = match key {
            DecisionHistoryKey::Ticket(id) => run.ticket(*id).is_none(),
            DecisionHistoryKey::Attempt(id) => run.attempt(*id).is_none(),
            DecisionHistoryKey::Trace(id) => run.trace(*id).is_none(),
        };
        assert!(gone, "{label}: {key:?} left the live state");
        assert!(
            matches!(run.location(key), DecisionHistoryLocation::Archived { .. }),
            "{label}: {key:?} is archived"
        );
        assert_eq!(
            run.load(key, store)
                .expect("archived history should load")
                .as_ref(),
            Some(record),
            "{label}: {key:?} loads back equal"
        );
    }
}

/// The scenario up to a queued, unapplied commit: returns the archived keys
/// and what was live for each.
fn resolve_and_commit(
    run: &mut impl Run,
    store: &BlobStore,
) -> (Vec<DecisionHistoryKey>, Vec<DecisionArchiveRecord>) {
    let keys = resolve_ticket(run);
    let live = live_records(run, &keys);
    commit_pending(run, &keys, store);
    (keys, live)
}

/// Settles a copy taken while the commit was queued: it applies the archive
/// and reaches `expected_hash`, the hash of the run it was copied from once
/// that run applied it too.
fn settles_like(
    run: &mut impl Run,
    expected_hash: &str,
    keys: &[DecisionHistoryKey],
    live: &[DecisionArchiveRecord],
    store: &BlobStore,
    label: &str,
) {
    assert_eq!(
        run.settle(),
        [MaintenanceDisposition::Applied],
        "{label}: the queued commit applies"
    );
    assert_eq!(run.checkpoint_hash_now(), expected_hash, "{label}");
    assert_archived(run, keys, live, store, label);
}

/// A ticket ID the run never held whose locator bucket holds archived keys.
fn never_held_key_in_an_archived_bucket(keys: &[DecisionHistoryKey]) -> DecisionHistoryKey {
    let buckets = keys
        .iter()
        .map(|key| decision_history_page_key(key).expect("page key"))
        .collect::<BTreeSet<_>>();
    (1_000..1_000_000)
        .map(|id| DecisionHistoryKey::Ticket(DecisionTicketId::new(id)))
        .find(|key| buckets.contains(&decision_history_page_key(key).expect("page key")))
        .expect("some never-held ticket ID shares a locator bucket")
}

#[test]
fn an_archived_ticket_leaves_the_live_state_and_loads_back_equal() {
    fn check(run: &mut impl Run, label: &str) {
        let store = BlobStore::default();
        let keys = resolve_ticket(run);
        let live = live_records(run, &keys);
        for (key, record) in keys.iter().zip(&live) {
            assert_eq!(
                run.load(key, &store).expect("hot history loads").as_ref(),
                Some(record),
                "{label}: hot {key:?} loads as live"
            );
        }
        assert_eq!(
            archive(run, &keys, &store),
            [MaintenanceDisposition::Applied],
            "{label}"
        );
        assert_archived(run, &keys, &live, &store, label);

        // A key the run never held, in a locator bucket the archive made
        // resident, is absent and loads as `None` from a provider that
        // serves only blobs.
        let never_held = never_held_key_in_an_archived_bucket(&keys);
        assert_eq!(
            run.location(&never_held),
            DecisionHistoryLocation::Absent,
            "{label}"
        );
        assert_eq!(
            run.load(&never_held, &store)
                .expect("a never-held key in a resident bucket loads"),
            None,
            "{label}"
        );
    }

    check(&mut Canwu::demo(136).expect("demo run"), "Canwu");
    check(
        &mut Canwu::demo(136)
            .expect("demo run")
            .into_compacted()
            .expect("compact run"),
        "CompactedCanwu",
    );
}

#[test]
fn an_archived_ticket_is_identical_after_seal() {
    let store = BlobStore::default();
    let mut canwu = Canwu::demo(136).expect("demo run");
    let (keys, live) = resolve_and_commit(&mut canwu, &store);
    let mut compact = Canwu::demo(136)
        .expect("demo run")
        .into_compacted()
        .expect("compact run");
    assert_eq!(resolve_and_commit(&mut compact, &store).0, keys);

    // While the commit is queued: a seal of the compact run, a release of
    // its fork, and a seal of the `Canwu` run turned compact.
    let mut released = compact.fork();
    assert!(compact.seal_evidence().expect("seal").is_some());
    assert!(released.release_evidence().expect("release").is_some());
    let mut sealed_canwu = canwu.fork().into_compacted().expect("compact copy");
    assert!(sealed_canwu.seal_evidence().expect("seal").is_some());

    assert_eq!(
        canwu.settle(),
        [MaintenanceDisposition::Applied],
        "unsealed"
    );
    let applied = canwu.checkpoint_hash().to_owned();
    assert_archived(&canwu, &keys, &live, &store, "unsealed");
    settles_like(
        &mut compact,
        &applied,
        &keys,
        &live,
        &store,
        "sealed while queued",
    );
    settles_like(
        &mut released,
        &applied,
        &keys,
        &live,
        &store,
        "released while queued",
    );
    settles_like(
        &mut sealed_canwu,
        &applied,
        &keys,
        &live,
        &store,
        "Canwu sealed while queued",
    );

    // And after the apply.
    assert!(compact.seal_evidence().expect("seal").is_some());
    assert_eq!(compact.checkpoint_hash(), applied);
    assert_archived(&compact, &keys, &live, &store, "sealed after the apply");
}

#[test]
fn an_archived_ticket_is_identical_after_restore() {
    let store = BlobStore::default();
    let mut canwu = Canwu::demo(136).expect("demo run");
    let (keys, live) = resolve_and_commit(&mut canwu, &store);
    let queued = canwu.checkpoint_hash().to_owned();

    // Saved and restored, or replayed, while the commit is queued.
    let (checkpoint, hash) = canwu
        .continuation_checkpoint()
        .expect("continuation checkpoint while queued");
    let mut continued =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &[])
            .expect("a queued commit should continue");
    let mut restored = Canwu::from_checkpoint_journal(
        canwu
            .checkpoint_journal()
            .expect("checkpoint journal while queued"),
    )
    .expect("a queued commit should restore");
    let mut replayed = Canwu::replay_from_journal(&[], &canwu.replay_journal())
        .expect("a journal ending in a queued commit should replay");
    let mut sealed = Canwu::demo(136)
        .expect("demo run")
        .into_compacted()
        .expect("compact run");
    resolve_and_commit(&mut sealed, &store);
    assert!(sealed.seal_evidence().expect("seal").is_some());
    let (checkpoint, hash) = sealed
        .continuation_checkpoint()
        .expect("continuation checkpoint of a sealed run while queued");
    let mut sealed_continued =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &[])
            .expect("a sealed queued commit should continue");
    for (label, hash) in [
        ("continuation", continued.checkpoint_hash()),
        ("checkpoint journal", restored.checkpoint_hash()),
        ("exact replay", replayed.checkpoint_hash()),
        ("sealed continuation", sealed_continued.checkpoint_hash()),
    ] {
        assert_eq!(hash, queued, "{label} while queued");
    }

    assert_eq!(canwu.settle(), [MaintenanceDisposition::Applied]);
    let applied = canwu.checkpoint_hash().to_owned();
    settles_like(
        &mut continued,
        &applied,
        &keys,
        &live,
        &store,
        "continuation while queued",
    );
    settles_like(
        &mut restored,
        &applied,
        &keys,
        &live,
        &store,
        "checkpoint journal while queued",
    );
    settles_like(
        &mut replayed,
        &applied,
        &keys,
        &live,
        &store,
        "exact replay while queued",
    );
    settles_like(
        &mut sealed_continued,
        &applied,
        &keys,
        &live,
        &store,
        "sealed continuation while queued",
    );

    // And after the apply.
    restores_after_the_apply(&canwu, &keys, &live, &store);
}

/// A continuation restore, a checkpoint-journal restore, and an exact replay
/// of a run that applied the archive reach its hash and answer alike.
fn restores_after_the_apply(
    canwu: &Canwu,
    keys: &[DecisionHistoryKey],
    live: &[DecisionArchiveRecord],
    store: &BlobStore,
) {
    let applied = canwu.checkpoint_hash();
    let (checkpoint, hash) = canwu
        .continuation_checkpoint()
        .expect("continuation checkpoint after the apply");
    let continued = CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &[])
        .expect("the archived run should continue");
    let restored = Canwu::from_checkpoint_journal(
        canwu
            .checkpoint_journal()
            .expect("checkpoint journal after the apply"),
    )
    .expect("the archived run should restore");
    let replayed = Canwu::replay_from_journal(&[], &canwu.replay_journal())
        .expect("the archive commit should replay");
    assert_eq!(
        continued.checkpoint_hash(),
        applied,
        "continuation after the apply"
    );
    assert_eq!(
        restored.checkpoint_hash(),
        applied,
        "checkpoint journal after the apply"
    );
    assert_eq!(
        replayed.checkpoint_hash(),
        applied,
        "exact replay after the apply"
    );
    assert_archived(
        &continued,
        keys,
        live,
        store,
        "continuation after the apply",
    );
    assert_archived(
        &restored,
        keys,
        live,
        store,
        "checkpoint journal after the apply",
    );
    assert_archived(&replayed, keys, live, store, "exact replay after the apply");
}

#[test]
fn an_archived_ticket_is_identical_after_fork() {
    fn check(run: &mut impl Run, label: &str) {
        let store = BlobStore::default();
        let (keys, live) = resolve_and_commit(run, &store);
        // A fork taken while the commit is queued applies it on its own.
        let mut forked = run.fork_run();
        assert_eq!(run.settle(), [MaintenanceDisposition::Applied], "{label}");
        let applied = run.checkpoint_hash_now();
        assert_archived(run, &keys, &live, &store, label);
        settles_like(&mut forked, &applied, &keys, &live, &store, label);
        // A fork of the applied run answers alike.
        let after = run.fork_run();
        assert_eq!(after.checkpoint_hash_now(), applied, "{label}");
        assert_archived(&after, &keys, &live, &store, label);
    }

    check(&mut Canwu::demo(136).expect("demo run"), "Canwu fork");
    check(
        &mut Canwu::demo(136)
            .expect("demo run")
            .into_compacted()
            .expect("compact run"),
        "CompactedCanwu fork",
    );
}

#[test]
fn a_commit_behind_a_decision_in_its_boundary_is_rejected_stale_then_retried() {
    fn check(run: &mut impl Run) {
        let store = BlobStore::default();
        let keys = resolve_ticket(run);
        let prepared = run.prepare(&keys).expect("terminal history should prepare");
        let unstored = run
            .commit(&prepared, &BlobStore::default())
            .expect_err("blobs the provider cannot read do not commit");
        assert_eq!(unstored.code, ErrorCode::InvalidDecision);
        for blob in &prepared.blobs {
            store.store_decision_archive(blob).expect("store blob");
        }
        run.commit(&prepared, &store)
            .expect("the stored archive should commit");
        let revision = run.revision_now();
        run.queue(DecisionIngressRequest::new(
            LATE_DECISION,
            revision,
            DecisionMutation::Cancel {
                ticket_id: DecisionTicketId::new(99),
                expected_version: 1,
                reason: "no-such-ticket".to_owned(),
            },
        ));
        assert_eq!(run.settle(), [MaintenanceDisposition::RejectedStale]);
        for key in &keys {
            assert_eq!(run.location(key), DecisionHistoryLocation::Hot);
        }

        // Archiving the late attempt alone returns the hot history to where
        // the first preparation saw it, so preparing again repeats the
        // rejected commit's token. The decided commit does not block it.
        assert_eq!(
            archive(run, &[DecisionHistoryKey::Attempt(LATE_DECISION)], &store),
            [MaintenanceDisposition::Applied]
        );
        let again = commit_pending(run, &keys, &store);
        assert_eq!(again.token, prepared.token);
        assert_eq!(run.settle(), [MaintenanceDisposition::Applied]);
        for key in &keys {
            assert!(matches!(
                run.location(key),
                DecisionHistoryLocation::Archived { .. }
            ));
        }
    }

    let mut canwu = Canwu::demo(137).expect("demo run");
    check(&mut canwu);
    // The journal holds the rejected commit and the applied one that shares
    // its token; an exact replay reaches the same state.
    let replayed = Canwu::replay_from_journal(&[], &canwu.replay_journal())
        .expect("a journal with a repeated archive token should replay");
    assert_eq!(replayed.checkpoint_hash(), canwu.checkpoint_hash());
    check(
        &mut Canwu::demo(137)
            .expect("demo run")
            .into_compacted()
            .expect("compact run"),
    );
}
