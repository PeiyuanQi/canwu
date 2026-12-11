//! G-138 step A: the fiscal archive horizon.
//!
//! A fiscal root that sets `archive_horizon_min_age` stamps applied archive
//! commits with their settlement time, at most
//! `ARCHIVE_HORIZON_STAMPS_PER_AGE` times per minimum age. A horizon commit
//! ([`prepare_fiscal_archive_horizon`]) moves the archive's base to the
//! newest stamped commit that settled before `now − archive_horizon_min_age`;
//! its lookup index covers the commits from the base on. Once it applied,
//! the reachability manifest stops at the base, so a sweep deletes the
//! commits behind it and the store levels off. Lookups behind the base
//! answer `BehindHorizon`, duplicate cycles stay refused by the watermarks,
//! a save older than the host's sweep floor is refused at load with
//! `ArchiveBehindHorizon`, and without the opt-in nothing changes.
//!
//! The minimum age here is 6 minutes, so the stamp interval is its floor of
//! one minute, and every commit, two minutes apart, is stamped. Every test
//! runs on a compacted run; the last also compares the compacted run with
//! its unsealed fork and an exact replay.

mod support;

use canwu_api::{
    ArchiveBehindHorizonV1, ArchiveSweepFloorV1, ArchiveSweepHandle, ArchivedRecordV1,
    BoundaryRequest, Canwu, CanwuError, CanwuRun, CompactedCanwu, DomainRecordVersionRef,
    ErrorCode, PluginArchiveObjectProvider, Scenario, SimDuration, SimTime,
    StatePageRetentionLedger, archive_sweep_keep_set, canonical_hash,
};
use canwu_fiscal::{
    FISCAL_ARCHIVE_BLOB_NAMESPACE, FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
    FISCAL_ARCHIVE_LOOKUP_PAGE_NAMESPACE, FISCAL_ARCHIVE_MAINTENANCE_EVENT,
    FISCAL_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE, FISCAL_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
    FISCAL_CYCLE_ARCHIVED, FiscalAction, FiscalActionDisposition, FiscalActionIssuer,
    FiscalArchiveCommitStampV1, FiscalArchiveError, FiscalArchiveHorizonV1,
    FiscalArchiveIndexDirectoryV1, FiscalArchiveIngressReceiptV1, FiscalArchiveKeyV1,
    FiscalArchiveRetentionHandleV1, FiscalArchiveRetentionPhaseV1, FiscalArchiveStore,
    FiscalArchivedRecordV1, FiscalBookStatus, FiscalIssuerRole, FiscalPaymentForm, FiscalRebinding,
    FiscalRootRecord, FiscalSettledAction, FiscalState, PLUGIN_NAME, PreparedFiscalArchiveBatchV1,
    archived_fiscal_record, audit_fiscal_archive, check_fiscal_archive_restore,
    enqueue_fiscal_archive, finalize_fiscal_archive_retention, fiscal_archive_floor_key,
    fiscal_archive_reference, fiscal_archive_sweep_floor, fiscal_root_reference,
    live_fiscal_archive_lookup_pages, load_fiscal_state, prepare_fiscal_archive,
    prepare_fiscal_archive_horizon,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;
use support::{
    AUDITOR_COMMISSION, Draft, Fixture, MemoryEvidenceArchive, PRINCIPAL, RULE, TREASURY_AUTHORITY,
    assessment, catalog, current_commission, draft, renewal_at, scenario, scenario_from_records,
    scenario_from_state, seal, submit_sealed, treasury, treasury_scope,
};

/// The archive horizon's minimum age the opted-in runs set.
fn min_age() -> SimDuration {
    SimDuration::minutes(6)
}

fn cycle_id(cycle: usize) -> String {
    format!("{:04}", 2000 + cycle)
}

fn book_key(scope: usize, cycle: usize) -> FiscalArchiveKeyV1 {
    FiscalArchiveKeyV1::Book {
        scope_binding_id: treasury_scope(scope),
        accounting_cycle_id: cycle_id(cycle),
    }
}

/// A closed book of one assessment, authored with the state.
fn closed_book(state: &mut FiscalState, scope: usize, cycle: usize, assessed: u64) {
    let cycle = cycle_id(cycle);
    state
        .add_assessment(canwu_fiscal::FiscalAssessment {
            id: format!("authored.{scope}.{cycle}"),
            rule_id: RULE.to_owned(),
            scope_binding_id: treasury_scope(scope),
            accounting_cycle_id: cycle.clone(),
            quantity: assessed,
            unit: "grain".to_owned(),
            payment_form: FiscalPaymentForm::Grain,
            commutation_quote: None,
            created_at: SimTime::EPOCH,
            source_action_id: None,
        })
        .expect("authored assessment");
    state
        .ledgers
        .get_mut(&treasury_scope(scope))
        .and_then(|ledger| ledger.books.get_mut(&cycle))
        .expect("the authored book")
        .status = FiscalBookStatus::Closed {
        closed_by: FiscalRebinding {
            action_id: "authored.close".to_owned(),
            issuer: FiscalActionIssuer {
                binding_id: TREASURY_AUTHORITY.to_owned(),
                role: FiscalIssuerRole::Principal,
                actor: Some(PRINCIPAL),
                authority_basis: None,
            },
            rebound_at: SimTime::EPOCH,
        },
    };
}

/// Closed books `(scope, cycle, assessed)`, with the horizon opt-in or
/// without it.
fn books(opted_in: bool, books: &[(usize, usize, u64)]) -> Scenario {
    scenario(|state| {
        if opted_in {
            state.root.archive_horizon_min_age = Some(min_age());
        }
        for &(scope, cycle, assessed) in books {
            closed_book(state, scope, cycle, assessed);
        }
    })
}

/// `cycles` closed books of scope 0.
fn scope_books(opted_in: bool, cycles: usize) -> Scenario {
    books(
        opted_in,
        &(0..cycles).map(|cycle| (0, cycle, 10)).collect::<Vec<_>>(),
    )
}

fn compact(fixture: &Fixture, scenario: Scenario) -> CompactedCanwu {
    fixture
        .runtime(scenario)
        .into_compacted()
        .expect("compact interface")
}

/// A run the tests drive: a full run or a compacted one.
trait Run: CanwuRun {
    fn settle_minute(&mut self);
}

impl Run for Canwu {
    fn settle_minute(&mut self) {
        self.advance_canonical(SimDuration::minutes(1))
            .expect("fixture boundaries");
    }
}

impl Run for CompactedCanwu {
    fn settle_minute(&mut self) {
        self.advance_canonical(SimDuration::minutes(1))
            .expect("compact boundaries");
    }
}

fn state<R: CanwuRun + ?Sized>(run: &R) -> FiscalState {
    load_fiscal_state(run)
        .expect("fiscal state")
        .expect("a fiscal state")
}

/// A fiscal archive store a sweep can delete from.
#[derive(Default)]
struct SweepStore {
    objects: RwLock<BTreeMap<(String, String), Vec<u8>>>,
}

impl SweepStore {
    fn namespace(&self, namespace: &str) -> BTreeMap<String, Vec<u8>> {
        self.objects
            .read()
            .unwrap()
            .iter()
            .filter(|((stored, _), _)| stored == namespace)
            .map(|((_, id), bytes)| (id.clone(), bytes.clone()))
            .collect()
    }

    fn ids(&self, namespace: &str) -> BTreeSet<String> {
        self.namespace(namespace).into_keys().collect()
    }

    fn count(&self, namespace: &str) -> usize {
        self.ids(namespace).len()
    }

    /// Objects and bytes the store holds.
    fn measure(&self) -> (usize, usize) {
        let objects = self.objects.read().unwrap();
        (objects.len(), objects.values().map(Vec::len).sum())
    }

    fn has(&self, namespace: &str, id: &str) -> bool {
        self.objects
            .read()
            .unwrap()
            .contains_key(&(namespace.to_owned(), id.to_owned()))
    }

    fn copy(&self) -> Self {
        Self {
            objects: RwLock::new(self.objects.read().unwrap().clone()),
        }
    }

    fn delete<'a>(&self, namespace: &str, ids: impl IntoIterator<Item = &'a String>) {
        let mut objects = self.objects.write().unwrap();
        for id in ids {
            objects.remove(&(namespace.to_owned(), id.clone()));
        }
    }

    /// Deletes every object `keep` does not name and returns how many.
    fn sweep(&self, keep: &BTreeMap<String, BTreeSet<String>>) -> usize {
        let mut objects = self.objects.write().unwrap();
        let before = objects.len();
        objects
            .retain(|(namespace, id), _| keep.get(namespace).is_some_and(|ids| ids.contains(id)));
        before - objects.len()
    }
}

impl FiscalArchiveStore for SweepStore {
    fn store_fiscal_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), FiscalArchiveError> {
        self.objects
            .write()
            .unwrap()
            .insert((namespace.to_owned(), object_id.to_owned()), bytes.to_vec());
        Ok(())
    }

    fn load_fiscal_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, FiscalArchiveError> {
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }

    fn persist_fiscal_archive_retention(
        &self,
        _handle: &FiscalArchiveRetentionHandleV1,
    ) -> Result<(), FiscalArchiveError> {
        Ok(())
    }

    fn finalize_fiscal_archive_retention(
        &self,
        _handle_id: &str,
        _phase: FiscalArchiveRetentionPhaseV1,
    ) -> Result<(), FiscalArchiveError> {
        Ok(())
    }
}

impl PluginArchiveObjectProvider for SweepStore {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        Ok(self.load_fiscal_archive_object(namespace, object_id)?)
    }
}

/// Two stores fed the same writes: the host's, read back, and a mirror.
struct Tee<'a> {
    primary: &'a SweepStore,
    mirror: &'a SweepStore,
}

impl FiscalArchiveStore for Tee<'_> {
    fn store_fiscal_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), FiscalArchiveError> {
        self.primary
            .store_fiscal_archive_object(namespace, object_id, bytes)?;
        self.mirror
            .store_fiscal_archive_object(namespace, object_id, bytes)
    }

    fn load_fiscal_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, FiscalArchiveError> {
        self.primary
            .load_fiscal_archive_object(namespace, object_id)
    }

    fn persist_fiscal_archive_retention(
        &self,
        _handle: &FiscalArchiveRetentionHandleV1,
    ) -> Result<(), FiscalArchiveError> {
        Ok(())
    }

    fn finalize_fiscal_archive_retention(
        &self,
        _handle_id: &str,
        _phase: FiscalArchiveRetentionPhaseV1,
    ) -> Result<(), FiscalArchiveError> {
        Ok(())
    }
}

/// The plugin objects the run's reachability manifest marks, as a
/// continuation-only host builds it.
fn marked(
    run: &CompactedCanwu,
    provider: &dyn PluginArchiveObjectProvider,
) -> BTreeMap<String, BTreeSet<String>> {
    run.archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), provider)
        .expect("a reachability manifest")
        .plugin_objects
}

/// Sweeps `store` down to what the run's manifest and the host's handles
/// keep, and returns how many objects it deleted.
fn sweep(run: &CompactedCanwu, store: &SweepStore, handles: &[ArchiveSweepHandle]) -> usize {
    let manifest = run
        .archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), store)
        .expect("a reachability manifest");
    let keep = archive_sweep_keep_set(&manifest, handles).expect("a keep set");
    store.sweep(&keep)
}

/// Queues `prepared`, settles it, acknowledges its handle, and settles the
/// acknowledgement.
fn commit<R: Run>(
    run: &mut R,
    store: &dyn FiscalArchiveStore,
    prepared: &PreparedFiscalArchiveBatchV1,
) -> FiscalArchiveIngressReceiptV1 {
    let receipt = enqueue_fiscal_archive(run, prepared, store).expect("the commit is queued");
    run.settle_minute();
    finalize_fiscal_archive_retention(run, store, &receipt).expect("finalized");
    run.settle_minute();
    receipt
}

/// Archives one closed book (with any totals it completes and the head
/// receipt).
fn archive_one<R: Run>(
    run: &mut R,
    store: &dyn FiscalArchiveStore,
) -> PreparedFiscalArchiveBatchV1 {
    let prepared = prepare_fiscal_archive(&*run, 1, store).expect("an archive batch");
    commit(run, store, &prepared);
    prepared
}

/// Archives one closed book in a horizon commit prepared now, and checks it
/// applied.
fn archive_horizon<R: Run>(
    run: &mut R,
    store: &dyn FiscalArchiveStore,
) -> PreparedFiscalArchiveBatchV1 {
    let now = run.time();
    let prepared = prepare_fiscal_archive_horizon(&*run, 1, store, now).expect("a horizon batch");
    assert!(prepared.directory.horizon.is_some());
    commit(run, store, &prepared);
    let head = state(&*run);
    assert_eq!(head.archive.horizon, prepared.directory.horizon);
    assert!(head.archive.pending_handles.is_empty());
    prepared
}

fn lookup(
    run: &CompactedCanwu,
    store: &dyn FiscalArchiveStore,
    key: &FiscalArchiveKeyV1,
) -> ArchivedRecordV1<FiscalArchivedRecordV1> {
    archived_fiscal_record(&state(run), store, key).expect("an archive lookup")
}

/// The answer for a key behind the run's horizon.
fn behind(run: &CompactedCanwu) -> ArchivedRecordV1<FiscalArchivedRecordV1> {
    let horizon = state(run).archive.horizon.expect("a horizon");
    ArchivedRecordV1::BehindHorizon(ArchiveBehindHorizonV1::new(
        horizon.before,
        horizon.base_revision,
    ))
}

fn assert_refused(result: Result<PreparedFiscalArchiveBatchV1, FiscalArchiveError>, code: &str) {
    match result {
        Err(FiscalArchiveError::Mismatch(message)) if message.starts_with(code) => {}
        Err(other) => panic!("expected {code}, got {other}"),
        Ok(_) => panic!("expected {code}, got a batch"),
    }
}

fn maintenance(run: &CompactedCanwu) -> Vec<String> {
    run.events()
        .iter()
        .filter(|event| {
            event.kind.plugin_identity() == Some((PLUGIN_NAME, FISCAL_ARCHIVE_MAINTENANCE_EVENT))
        })
        .map(|event| event.summary.clone())
        .collect()
}

fn outcome(run: &CompactedCanwu, action_id: &str) -> FiscalSettledAction {
    FiscalSettledAction::from_events(run.events())
        .into_iter()
        .rev()
        .find(|settled| settled.action_id == action_id)
        .unwrap_or_else(|| panic!("{action_id} settles"))
}

/// Asserts that `store` holds exactly the archive window of `head` (review
/// C1): the directories from the head back to the horizon's base (or the
/// first commit), their blobs, membership and temporal pages, and the
/// lookup pages reachable from the head directory's lookup root; nothing
/// else.
fn assert_store_is_window(store: &SweepStore, head: &FiscalState, label: &str) {
    let base = head
        .archive
        .horizon
        .as_ref()
        .map(|horizon| horizon.base_root.clone());
    let mut expected = BTreeMap::<&str, BTreeSet<String>>::new();
    let mut next = head.archive.directory_root.clone();
    while let Some(root) = next {
        let bytes = store
            .load_fiscal_archive_object(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE, &root)
            .expect("a store read")
            .unwrap_or_else(|| panic!("{label}: window directory {root} is kept"));
        let directory: FiscalArchiveIndexDirectoryV1 =
            serde_json::from_slice(&bytes).expect("a directory");
        for (namespace, ids) in [
            (FISCAL_ARCHIVE_BLOB_NAMESPACE, directory.blob_ids),
            (
                FISCAL_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
                directory.membership_pages,
            ),
            (
                FISCAL_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
                directory.temporal_pages,
            ),
        ] {
            expected.entry(namespace).or_default().extend(ids);
        }
        next = if base.as_ref() == Some(&root) {
            None
        } else {
            directory.previous_root
        };
        expected
            .entry(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
            .or_default()
            .insert(root);
    }
    expected.insert(
        FISCAL_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        live_fiscal_archive_lookup_pages(head, store, std::iter::empty())
            .expect("the head's lookup index"),
    );
    let mut total = 0;
    for (namespace, ids) in &expected {
        assert_eq!(&store.ids(namespace), ids, "{label}: {namespace}");
        total += ids.len();
    }
    assert_eq!(
        store.measure().0,
        total,
        "{label}: objects outside the window"
    );
}

/// A1. At a constant record rate, rounds of three commits and a horizon
/// commit, each followed by a sweep, leave a store that holds exactly the
/// window: the directories from the head to the base, their blobs and
/// pages, and the head's lookup index, nothing else (review C1: the count
/// of lookup pages follows the shape of the index, so it is checked by
/// structure, not by a percentage). The bytes stay within 1.5 times what
/// the first sweep after a horizon left. One round adds a batch that
/// settles stale beside its horizon, and one acknowledges a commit a
/// commit late. The base is the newest stamped
/// commit that settled before the horizon time, and the stamps behind it
/// leave the head.
#[test]
#[allow(clippy::too_many_lines)]
fn the_archive_store_levels_off_past_the_horizon() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 64));
    let store = SweepStore::default();
    // Two commits ahead of the rounds, so that the first horizon has a
    // stamped commit before its horizon time to cut at.
    for _ in 0..2 {
        archive_one(&mut run, &store);
    }
    let mut archived = 2;
    let mut first = None;
    for round in 0..12 {
        if round == 6 {
            // A late acknowledgement: the first commit of the round is
            // acknowledged with the second.
            let late = prepare_fiscal_archive(&run, 1, &store).expect("a batch");
            let late = enqueue_fiscal_archive(&mut run, &late, &store).expect("queued");
            run.settle_minute();
            run.settle_minute();
            let next = prepare_fiscal_archive(&run, 1, &store).expect("a batch");
            let next = enqueue_fiscal_archive(&mut run, &next, &store).expect("queued");
            run.settle_minute();
            for receipt in [&late, &next] {
                finalize_fiscal_archive_retention(&mut run, &store, receipt).expect("finalized");
            }
            run.settle_minute();
            archive_one(&mut run, &store);
        } else {
            for _ in 0..3 {
                archive_one(&mut run, &store);
            }
        }
        archived += 3;
        let stamps = state(&run).archive.commit_stamps;
        let now = run.time();
        let horizon_batch =
            prepare_fiscal_archive_horizon(&run, 1, &store, now).expect("a horizon batch");
        // A batch prepared from the same root, admitted after the horizon
        // commit: it settles stale.
        let stale = (round == 4).then(|| prepare_fiscal_archive(&run, 1, &store).expect("a batch"));
        let mut receipts =
            vec![enqueue_fiscal_archive(&mut run, &horizon_batch, &store).expect("queued")];
        if let Some(stale) = &stale {
            receipts.push(enqueue_fiscal_archive(&mut run, stale, &store).expect("queued"));
        }
        let settled_before = maintenance(&run).len();
        run.settle_minute();
        if stale.is_some() {
            let settled = maintenance(&run)[settled_before..].to_vec();
            assert!(settled[0].contains(" as applied:"), "{settled:?}");
            assert!(settled[1].contains(" as stale:"), "{settled:?}");
        }
        for receipt in &receipts {
            finalize_fiscal_archive_retention(&mut run, &store, receipt).expect("finalized");
        }
        run.settle_minute();
        archived += 1;

        let head = state(&run);
        assert!(head.archive.pending_handles.is_empty());
        let horizon = head.archive.horizon.clone().expect("a horizon");
        assert_eq!(Some(&horizon), horizon_batch.directory.horizon.as_ref());
        // The base is the newest stamp before the horizon time.
        let (base, base_stamp) = stamps
            .iter()
            .rev()
            .find(|(_, stamp)| stamp.at < horizon.before)
            .expect("a stamp before the horizon time");
        assert_eq!(horizon.base_revision, *base);
        assert_eq!(horizon.base_root, base_stamp.directory_root);
        assert!(
            stamps
                .range(*base + 1..)
                .all(|(_, stamp)| stamp.at >= horizon.before)
        );
        assert_eq!(head.archive.commit_stamps.keys().next(), Some(base));

        sweep(&run, &store, &[]);
        audit_fiscal_archive(&store, &head).expect("the archive audits after the sweep");
        let window = head.archive.committed_batch_count - horizon.base_revision + 1;
        assert_eq!(
            u64::try_from(store.count(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)).unwrap(),
            window,
            "round {round}"
        );
        assert!(matches!(
            lookup(&run, &store, &book_key(0, archived - 1)),
            ArchivedRecordV1::Found(FiscalArchivedRecordV1::Book(_))
        ));
        assert_eq!(lookup(&run, &store, &book_key(0, 0)), behind(&run));
        assert_store_is_window(&store, &head, &format!("round {round}"));
        let bytes = store.measure().1;
        match first {
            None => first = Some(bytes),
            Some(reference) => assert!(
                bytes * 2 <= reference * 3,
                "round {round}: {bytes} bytes against {reference}"
            ),
        }
    }
}

/// A2. The same horizon batch queued twice settles once applied and once as
/// a stale duplicate. Cycle 2000 has its first book archived behind the
/// base and its last book archived by the horizon commit, which completes
/// the institution's totals with the sum of both. After the sweep, the book
/// behind the base answers `BehindHorizon`, a batch of an earlier head is
/// refused at enqueue, and a new assessment of the cycle is rejected in
/// either scope and in a scope that never had a book of it (the office
/// watermark).
#[test]
#[allow(clippy::too_many_lines)]
fn a_duplicate_behind_the_horizon_is_still_refused() {
    let fixture = Fixture::new();
    let mut authored: Vec<_> = (0..6).map(|cycle| (0, cycle, 10)).collect();
    authored.push((1, 0, 20));
    let mut run = compact(&fixture, books(true, &authored));
    let store = SweepStore::default();
    let first = archive_one(&mut run, &store);
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    let now = run.time();
    let prepared = prepare_fiscal_archive_horizon(&run, 1, &store, now).expect("a horizon batch");
    assert_eq!(
        prepared.selected_books[0].scope_binding_id,
        treasury_scope(1)
    );
    let applied = enqueue_fiscal_archive(&mut run, &prepared, &store).expect("queued");
    let duplicate = enqueue_fiscal_archive(&mut run, &prepared, &store).expect("queued again");
    assert_eq!(applied.retention_handle_id, duplicate.retention_handle_id);
    let before = maintenance(&run).len();
    run.settle_minute();
    let settled = maintenance(&run)[before..].to_vec();
    assert_eq!(settled.len(), 2, "{settled:?}");
    assert!(settled[0].contains(" as applied:"), "{settled:?}");
    assert!(settled[1].contains(" as stale duplicate:"), "{settled:?}");
    finalize_fiscal_archive_retention(&mut run, &store, &applied).expect("finalized");
    run.settle_minute();
    let horizon = state(&run).archive.horizon.expect("a horizon");
    assert_eq!(Some(&horizon), prepared.directory.horizon.as_ref());
    assert!(
        horizon.base_revision > 1,
        "the first commit is behind the base"
    );

    assert!(sweep(&run, &store, &[]) > 0);
    assert!(!store.has(
        FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
        &first.directory.id
    ));
    assert_eq!(lookup(&run, &store, &book_key(0, 0)), behind(&run));
    assert!(matches!(
        lookup(&run, &store, &book_key(1, 0)),
        ArchivedRecordV1::Found(FiscalArchivedRecordV1::Book(_))
    ));
    let ArchivedRecordV1::Found(FiscalArchivedRecordV1::InstitutionTotals(totals)) = lookup(
        &run,
        &store,
        &FiscalArchiveKeyV1::InstitutionTotals {
            institution: treasury(),
            accounting_cycle_id: cycle_id(0),
        },
    ) else {
        panic!("the totals of cycle 2000 resolve");
    };
    assert_eq!((totals.books, totals.totals[0].assessed), (2, 30));
    let error =
        enqueue_fiscal_archive(&mut run, &first, &store).expect_err("a batch of an earlier head");
    assert!(matches!(error, FiscalArchiveError::Mismatch(_)), "{error}");

    for (id, scope) in [("again.0", 0), ("again.1", 1), ("again.2", 2)] {
        submit_sealed(
            &mut run,
            vec![(
                PRINCIPAL,
                assessment(id, TREASURY_AUTHORITY, &treasury_scope(scope), &cycle_id(0)),
            )],
        );
        let outcome = outcome(&run, id);
        assert_eq!(
            outcome.disposition,
            FiscalActionDisposition::Rejected,
            "{id}"
        );
        assert!(
            outcome.reason.ends_with(FISCAL_CYCLE_ARCHIVED),
            "{id}: {}",
            outcome.reason
        );
    }
    audit_fiscal_archive(&store, &state(&run)).expect("the archive audits");
}

/// A3. A horizon commit queued and not settled is in the manifest of the
/// run after a seal and of a fork that released its evidence: a sweep of
/// either keeps every object it retains, and it then settles and audits.
/// The sweep backstop refuses while a host handle is `Prepared` or
/// `Verified`.
#[test]
fn the_manifest_covers_queued_commits_on_sealed_and_released_copies() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 12));
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    let now = run.time();
    let prepared = prepare_fiscal_archive_horizon(&run, 1, &store, now).expect("a horizon batch");
    let receipt = enqueue_fiscal_archive(&mut run, &prepared, &store).expect("queued");
    let handle = |phase| {
        let mut handle = prepared.retention.clone();
        handle.phase = phase;
        handle.sweep_handle()
    };
    let manifest = run
        .archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), &store)
        .expect("a reachability manifest");
    for phase in [
        FiscalArchiveRetentionPhaseV1::Prepared,
        FiscalArchiveRetentionPhaseV1::Verified,
    ] {
        let error = archive_sweep_keep_set(&manifest, &[handle(phase)])
            .expect_err("a handle still being written");
        assert_eq!(error.code, ErrorCode::ArchiveNotReady, "{phase:?}");
    }

    seal(&mut run, &MemoryEvidenceArchive::default());
    let mut released = run.fork();
    released
        .release_evidence()
        .expect("the fork releases its evidence");
    for (mut copy, copy_store) in [(run, store.copy()), (released, store.copy())] {
        let objects = marked(&copy, &copy_store);
        for (namespace, ids) in &prepared.retention.object_ids {
            for id in ids {
                assert!(
                    objects
                        .get(namespace)
                        .is_some_and(|marked| marked.contains(id)),
                    "the queued commit's {namespace} object {id} is marked"
                );
            }
        }
        sweep(
            &copy,
            &copy_store,
            &[handle(FiscalArchiveRetentionPhaseV1::DurableIngress)],
        );
        copy.settle_minute();
        finalize_fiscal_archive_retention(&mut copy, &copy_store, &receipt).expect("finalized");
        copy.settle_minute();
        let head = state(&copy);
        assert_eq!(head.archive.horizon, prepared.directory.horizon);
        audit_fiscal_archive(&copy_store, &head).expect("the queued commit settled whole");
        assert!(sweep(&copy, &copy_store, &[]) > 0);
        audit_fiscal_archive(&copy_store, &head).expect("the archive audits after the sweep");
    }
}

/// A4. The host's F372 rule and the engine's sweep leave the same lookup
/// pages. The host deletes, on finalizing an applied batch, its superseded
/// lookup pages, and on finalizing a stale or abandoned batch, that batch's
/// lookup pages less the live pages of the head and the queued commits. Its
/// store and a mirror that took the same writes and was swept by the
/// manifest hold the same lookup pages, byte for byte, once a horizon
/// applied and every handle is acknowledged.
#[test]
#[allow(clippy::too_many_lines)]
fn engine_marking_agrees_with_host_superseded_drops() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 16));
    let primary = SweepStore::default();
    let mirror = SweepStore::default();
    let tee = Tee {
        primary: &primary,
        mirror: &mirror,
    };
    let lookup_pages = FISCAL_ARCHIVE_LOOKUP_PAGE_NAMESPACE;
    // F372 for a batch the host finalized.
    let drop_applied = |batch: &PreparedFiscalArchiveBatchV1| {
        primary.delete(lookup_pages, &batch.superseded_lookup_pages);
    };
    let drop_unapplied = |run: &CompactedCanwu, batch: &PreparedFiscalArchiveBatchV1| {
        let live = live_fiscal_archive_lookup_pages(&state(run), &primary, std::iter::empty())
            .expect("the live lookup pages");
        primary.delete(
            lookup_pages,
            batch
                .lookup_pages
                .keys()
                .filter(|page| !live.contains(*page)),
        );
    };
    for _ in 0..5 {
        let batch = archive_one(&mut run, &tee);
        drop_applied(&batch);
    }

    // A batch stored and verified, never queued, and abandoned.
    let abandoned = prepare_fiscal_archive(&run, 2, &tee).expect("a batch");
    abandoned.store_and_verify(&tee).expect("stored");
    drop_unapplied(&run, &abandoned);

    // Two batches from one root: the first applies, the second goes stale.
    let applied = prepare_fiscal_archive(&run, 1, &tee).expect("a batch");
    let stale = prepare_fiscal_archive(&run, 3, &tee).expect("a batch");
    let applied_receipt = enqueue_fiscal_archive(&mut run, &applied, &tee).expect("queued");
    let stale_receipt = enqueue_fiscal_archive(&mut run, &stale, &tee).expect("queued");
    run.settle_minute();
    let head = state(&run);
    assert_eq!(
        head.archive.pending_handles[&stale_receipt.retention_handle_id].phase,
        FiscalArchiveRetentionPhaseV1::RejectedStale
    );
    finalize_fiscal_archive_retention(&mut run, &tee, &applied_receipt).expect("finalized");
    drop_applied(&applied);
    finalize_fiscal_archive_retention(&mut run, &tee, &stale_receipt).expect("finalized");
    drop_unapplied(&run, &stale);
    run.settle_minute();

    let horizon = archive_horizon(&mut run, &tee);
    assert!(!horizon.superseded_lookup_pages.is_empty());
    drop_applied(&horizon);
    let next = archive_one(&mut run, &tee);
    drop_applied(&next);
    assert!(state(&run).archive.pending_handles.is_empty());

    let before = mirror.namespace(lookup_pages);
    sweep(&run, &mirror, &[]);
    let swept = mirror.namespace(lookup_pages);
    assert!(
        swept.len() < before.len(),
        "the sweep drops lookup pages no index reaches"
    );
    assert_eq!(primary.namespace(lookup_pages), swept);
    audit_fiscal_archive(&primary, &state(&run)).expect("the host's store audits");
    audit_fiscal_archive(&mirror, &state(&run)).expect("the swept store audits");
}

/// A5. A host raises its sweep floor before each sweep. After this month's
/// sweep, the previous month's save restores as a run but fails the
/// restore check with `ArchiveBehindHorizon`, as does its walk; the latest
/// save passes, audits, and keeps archiving.
#[test]
fn a_restore_after_a_sweep_succeeds() {
    let fixture = Fixture::new();
    let plugins = fixture.plugins();
    let mut run = compact(&fixture, scope_books(true, 16));
    let store = SweepStore::default();
    let mut floor = ArchiveSweepFloorV1::default();
    let month = |run: &mut CompactedCanwu, commits: usize, floor: &mut ArchiveSweepFloorV1| {
        for _ in 0..commits {
            archive_one(run, &store);
        }
        archive_horizon(run, &store);
        floor.merge(&fiscal_archive_sweep_floor(&*run).expect("the fiscal floor"));
        assert!(sweep(run, &store, &[]) > 0);
        run.continuation_checkpoint().expect("a save")
    };
    let (previous, previous_hash) = month(&mut run, 5, &mut floor);
    let (latest, latest_hash) = month(&mut run, 4, &mut floor);
    let base = state(&run)
        .archive
        .horizon
        .expect("a horizon")
        .base_revision;
    assert_eq!(floor.base(&fiscal_archive_floor_key()), base);

    let old =
        CompactedCanwu::from_continuation_checkpoint_verified(previous, &previous_hash, &plugins)
            .expect("the previous save restores as a run");
    let error = check_fiscal_archive_restore(&old, &store, &floor)
        .expect_err("the previous save is behind the floor");
    assert!(is_behind_floor(&error), "{error}");
    let error = audit_fiscal_archive(&store, &state(&old)).expect_err("its walk meets a gap");
    assert!(is_behind_floor(&error), "{error}");

    let mut restored =
        CompactedCanwu::from_continuation_checkpoint_verified(latest, &latest_hash, &plugins)
            .expect("the latest save restores");
    assert_eq!(restored.checkpoint_hash(), run.checkpoint_hash());
    check_fiscal_archive_restore(&restored, &store, &floor).expect("the latest save loads");
    audit_fiscal_archive(&store, &state(&restored)).expect("the restored archive audits");
    assert!(matches!(
        lookup(&restored, &store, &book_key(0, 10)),
        ArchivedRecordV1::Found(FiscalArchivedRecordV1::Book(_))
    ));
    archive_one(&mut restored, &store);
    audit_fiscal_archive(&store, &state(&restored)).expect("the restored run keeps archiving");
}

/// Whether `error` is the `ArchiveBehindHorizon` refusal.
fn is_behind_floor(error: &FiscalArchiveError) -> bool {
    matches!(error, FiscalArchiveError::Runtime(error) if error.code == ErrorCode::ArchiveBehindHorizon)
}

/// A5, older head (review C2). An autosave between the horizon commit and
/// the durable save has the durable save's base but an older head. A sweep
/// from the newer save keeps the lookup index of its head only, so the
/// autosave's head index is gone: the restore check refuses it with
/// `ArchiveBehindHorizon`, naming its head revision, though its base is the
/// floor. The durable save passes.
#[test]
fn an_autosave_with_an_older_head_is_refused_after_a_sweep() {
    let fixture = Fixture::new();
    let plugins = fixture.plugins();
    let mut run = compact(&fixture, scope_books(true, 16));
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    archive_horizon(&mut run, &store);
    let (autosave, autosave_hash) = run.continuation_checkpoint().expect("an autosave");
    let autosave_head = state(&run).archive;
    for _ in 0..2 {
        archive_one(&mut run, &store);
    }
    let (durable, durable_hash) = run.continuation_checkpoint().expect("a durable save");
    let floor = fiscal_archive_sweep_floor(&run).expect("the fiscal floor");
    assert!(sweep(&run, &store, &[]) > 0);
    let horizon = state(&run).archive.horizon.expect("a horizon");
    assert_eq!(autosave_head.horizon.as_ref(), Some(&horizon));
    assert_eq!(
        floor.base(&fiscal_archive_floor_key()),
        horizon.base_revision
    );
    assert!(horizon.base_revision > 1);

    let old =
        CompactedCanwu::from_continuation_checkpoint_verified(autosave, &autosave_hash, &plugins)
            .expect("the autosave restores as a run");
    match check_fiscal_archive_restore(&old, &store, &floor) {
        Err(FiscalArchiveError::Runtime(error))
            if error.code == ErrorCode::ArchiveBehindHorizon =>
        {
            assert!(
                error
                    .message
                    .contains(&format!("revision {}", autosave_head.committed_batch_count)),
                "{error}"
            );
        }
        Err(other) => panic!("expected ArchiveBehindHorizon, got {other}"),
        Ok(()) => panic!("the autosave's head index was swept"),
    }

    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(durable, &durable_hash, &plugins)
            .expect("the durable save restores");
    check_fiscal_archive_restore(&restored, &store, &floor).expect("the durable save loads");
    audit_fiscal_archive(&store, &state(&restored)).expect("the durable save audits");
}

/// Review C15. Autosave A holds an unacknowledged stale handle that the
/// durable save D, with the same archive head, acknowledged. The sweep
/// from D drops the stale commit's directory, which no kept root names, so
/// loading A is refused with `ArchiveBehindHorizon` naming the handle,
/// though its head, base and lookup index are all kept. D passes.
#[test]
fn an_autosave_holding_an_acknowledged_stale_handle_is_refused_after_a_sweep() {
    let fixture = Fixture::new();
    let plugins = fixture.plugins();
    let mut run = compact(&fixture, scope_books(true, 16));
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    let now = run.time();
    let horizon = prepare_fiscal_archive_horizon(&run, 1, &store, now).expect("a horizon batch");
    let stale = prepare_fiscal_archive(&run, 1, &store).expect("a batch");
    let horizon_receipt = enqueue_fiscal_archive(&mut run, &horizon, &store).expect("queued");
    let stale_receipt = enqueue_fiscal_archive(&mut run, &stale, &store).expect("queued");
    run.settle_minute();
    finalize_fiscal_archive_retention(&mut run, &store, &horizon_receipt).expect("finalized");
    run.settle_minute();
    let held = state(&run).archive;
    assert_eq!(
        held.pending_handles[&stale_receipt.retention_handle_id].phase,
        FiscalArchiveRetentionPhaseV1::RejectedStale
    );
    let (autosave, autosave_hash) = run.continuation_checkpoint().expect("an autosave");

    finalize_fiscal_archive_retention(&mut run, &store, &stale_receipt).expect("finalized");
    run.settle_minute();
    let acknowledged = state(&run).archive;
    assert!(acknowledged.pending_handles.is_empty());
    assert_eq!(acknowledged.directory_root, held.directory_root);
    let (durable, durable_hash) = run.continuation_checkpoint().expect("a durable save");
    let floor = fiscal_archive_sweep_floor(&run).expect("the fiscal floor");
    assert!(floor.base(&fiscal_archive_floor_key()) > 1);
    assert!(sweep(&run, &store, &[]) > 0);
    assert!(!store.has(
        FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
        &stale.directory.id
    ));

    let old =
        CompactedCanwu::from_continuation_checkpoint_verified(autosave, &autosave_hash, &plugins)
            .expect("the autosave restores as a run");
    match check_fiscal_archive_restore(&old, &store, &floor) {
        Err(FiscalArchiveError::Runtime(error))
            if error.code == ErrorCode::ArchiveBehindHorizon =>
        {
            assert!(
                error.message.contains(&stale_receipt.retention_handle_id),
                "{error}"
            );
        }
        Err(other) => panic!("expected ArchiveBehindHorizon, got {other}"),
        Ok(()) => panic!("the autosave's stale directory was swept"),
    }

    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(durable, &durable_hash, &plugins)
            .expect("the durable save restores");
    check_fiscal_archive_restore(&restored, &store, &floor).expect("the durable save loads");
    audit_fiscal_archive(&store, &state(&restored)).expect("the durable save audits");
}

/// A5, two runs (review C3). The durable save D is written with its
/// reachability manifest and its floor; the live run then moves the base
/// past D's with a second horizon. The sweep keeps the union of D's and the
/// live manifests, and its floor is the lowest of D's and the live floor,
/// D's base. D then passes the restore check and audits; the live floor
/// alone would refuse D; a save older than D's base is refused.
#[test]
#[allow(clippy::too_many_lines)]
fn the_durable_save_restores_after_a_live_horizon_moves_the_base() {
    let fixture = Fixture::new();
    let plugins = fixture.plugins();
    let key = fiscal_archive_floor_key();
    let mut run = compact(&fixture, scope_books(true, 24));
    let store = SweepStore::default();
    for _ in 0..3 {
        archive_one(&mut run, &store);
    }
    let (older, older_hash) = run.continuation_checkpoint().expect("an older save");
    for _ in 0..2 {
        archive_one(&mut run, &store);
    }
    archive_horizon(&mut run, &store);
    for _ in 0..2 {
        archive_one(&mut run, &store);
    }
    // D, with its manifest and floor taken as it is written.
    let (durable, durable_hash) = run.continuation_checkpoint().expect("the durable save");
    let mut manifest = run
        .archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), &store)
        .expect("the durable save's manifest");
    let durable_floor = fiscal_archive_sweep_floor(&run).expect("the durable save's floor");
    let durable_base = durable_floor.base(&key);
    assert!(durable_base > 1);

    // The live run moves the base past D's.
    for _ in 0..4 {
        archive_one(&mut run, &store);
    }
    archive_horizon(&mut run, &store);
    let live_floor = fiscal_archive_sweep_floor(&run).expect("the live floor");
    assert!(live_floor.base(&key) > durable_base);
    manifest.merge(
        run.archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), &store)
            .expect("the live manifest"),
    );
    let mut floor = ArchiveSweepFloorV1::default();
    floor.merge(&ArchiveSweepFloorV1::lowest([&durable_floor, &live_floor]));
    assert_eq!(floor.base(&key), durable_base);
    let keep = archive_sweep_keep_set(&manifest, &[]).expect("a keep set");
    assert!(store.sweep(&keep) > 0);

    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(durable, &durable_hash, &plugins)
            .expect("the durable save restores");
    check_fiscal_archive_restore(&restored, &store, &floor).expect("the durable save loads");
    audit_fiscal_archive(&store, &state(&restored)).expect("the durable save audits");
    let error = check_fiscal_archive_restore(&restored, &store, &live_floor)
        .expect_err("the live floor alone refuses the durable save");
    assert!(is_behind_floor(&error), "{error}");
    check_fiscal_archive_restore(&run, &store, &floor).expect("the live run loads");
    audit_fiscal_archive(&store, &state(&run)).expect("the live run audits");

    let old = CompactedCanwu::from_continuation_checkpoint_verified(older, &older_hash, &plugins)
        .expect("the older save restores as a run");
    let error = check_fiscal_archive_restore(&old, &store, &floor)
        .expect_err("a save older than the durable save's base is refused");
    assert!(is_behind_floor(&error), "{error}");
}

/// Review C7. In a run with no horizon yet, a first horizon commit that is
/// queued but not settled marks no less than the run without it: its
/// directory carries a horizon, but none has applied, so every earlier
/// index stays marked, whatever the order of directory ids. A sweep with it
/// queued keeps every object a sweep without it keeps.
#[test]
fn a_sweep_beside_a_queued_first_horizon_keeps_what_it_kept() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 16));
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    let without = marked(&run, &store);
    let now = run.time();
    let prepared = prepare_fiscal_archive_horizon(&run, 1, &store, now).expect("a horizon batch");
    let receipt = enqueue_fiscal_archive(&mut run, &prepared, &store).expect("queued");
    assert!(state(&run).archive.horizon.is_none());
    let with = marked(&run, &store);
    for (namespace, ids) in &without {
        let kept = with.get(namespace).cloned().unwrap_or_default();
        assert!(
            ids.is_subset(&kept),
            "{namespace}: {:?} unmarked beside the queued horizon commit",
            ids.difference(&kept).collect::<Vec<_>>()
        );
    }
    assert!(with[FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE].contains(&receipt.directory_root));
    sweep(&run, &store, &[]);
    for (namespace, ids) in &without {
        for id in ids {
            assert!(store.has(namespace, id), "{namespace} {id} was swept");
        }
    }
    run.settle_minute();
    finalize_fiscal_archive_retention(&mut run, &store, &receipt).expect("finalized");
    run.settle_minute();
    assert_eq!(state(&run).archive.horizon, prepared.directory.horizon);
    audit_fiscal_archive(&store, &state(&run)).expect("the archive audits");
}

/// The fields of 0.30.0's fiscal archive head and verified commit. The
/// root is checked for G-138's key only: other packages of the release add
/// root fields of their own (review r2 C13).
const HEAD_FIELDS_0_30_0: [&str; 8] = [
    "directory_root",
    "archived_book_count",
    "archived_totals_count",
    "archived_receipt_count",
    "committed_batch_count",
    "receipt_sequence",
    "maintenance_receipts",
    "pending_handles",
];
const VERIFIED_FIELDS_0_30_0: [&str; 6] = [
    "expected_source_root",
    "selected_receipts",
    "selected_books",
    "directory_root",
    "lookup_root",
    "retention",
];

/// 0.30.0's archive directory, as `main` (`c4a2fae`) defines it.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Directory0300 {
    id: String,
    previous_root: Option<String>,
    blob_ids: Vec<String>,
    membership_pages: Vec<String>,
    temporal_pages: Vec<String>,
    archived_book_count: u64,
    archived_totals_count: u64,
    archived_receipt_count: u64,
    lookup_root: String,
    semantic_digest: String,
}

fn assert_fields_within(value: &serde_json::Value, fields: &[&str], label: &str) {
    let keys = value.as_object().expect("an object").keys();
    for key in keys {
        assert!(fields.contains(&key.as_str()), "{label} has field {key}");
    }
}

/// A6. A root without the opt-in adds no G-138 key: the root has no
/// `archive_horizon_min_age`, and the archive head, every directory, and a
/// verified commit hold only 0.30.0's fields; each directory reads back as 0.30.0's directory byte for byte
/// and has the id 0.30.0 computes. It stamps nothing, refuses a horizon
/// commit, and a sweep after its commits deletes nothing. No fiscal test
/// pins a literal digest of these encodings, so the comparison is with
/// 0.30.0's definitions.
#[test]
fn without_the_opt_in_nothing_changes() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(false, 8));
    let store = SweepStore::default();
    for _ in 0..4 {
        archive_one(&mut run, &store);
    }
    let head = state(&run);
    assert_eq!(head.root.archive_horizon_min_age, None);
    assert_eq!(head.archive.horizon, None);
    assert!(head.archive.commit_stamps.is_empty());
    let now = run.time();
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_unset",
    );
    assert_eq!(
        fiscal_archive_sweep_floor(&run).expect("the floor"),
        ArchiveSweepFloorV1::default()
    );
    let root = run
        .domain_record(&fiscal_root_reference().into_untyped())
        .expect("the fiscal root record");
    assert!(
        root.payload.get("archive_horizon_min_age").is_none(),
        "the root has no horizon key"
    );
    let archive = run
        .domain_record(&fiscal_archive_reference().into_untyped())
        .expect("the fiscal archive record");
    assert_fields_within(&archive.payload, &HEAD_FIELDS_0_30_0, "the archive head");
    assert_eq!(sweep(&run, &store, &[]), 0, "every commit stays reachable");
    assert_eq!(store.count(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE), 4);
    for (id, bytes) in store.namespace(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE) {
        let directory: Directory0300 = serde_json::from_slice(&bytes).expect("a 0.30.0 directory");
        assert_eq!(serde_json::to_vec(&directory).expect("encoded"), bytes);
        let mut detached = directory;
        detached.id.clear();
        detached.semantic_digest.clear();
        assert_eq!(
            canonical_hash("canwu.fiscal.archive-directory.v1", &detached).expect("a digest"),
            id
        );
    }
    let prepared = prepare_fiscal_archive(&run, 1, &store).expect("a batch");
    let verified = prepared.store_and_verify(&store).expect("verified");
    assert_fields_within(
        &serde_json::to_value(&verified).expect("encoded"),
        &VERIFIED_FIELDS_0_30_0,
        "the verified commit",
    );

    audit_fiscal_archive(&store, &head).expect("the archive audits");
}

/// A7. A horizon commit is refused while the archive has no commit, while a
/// retention handle or a stale receipt waits for acknowledgement, and when
/// its base would not move. One whose horizon time is not yet due when its
/// boundary settles it is recorded as stale and moves nothing. (The
/// apply-time handle check is not reached here: every event that adds a
/// handle also moves the source root, so a horizon prepared with no handle
/// open settles stale by its source root first.)
#[test]
fn a_horizon_is_refused_while_a_handle_is_open() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 12));
    let store = SweepStore::default();
    let now = run.time();
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_empty",
    );
    for _ in 0..3 {
        archive_one(&mut run, &store);
    }

    // A settled commit whose handle the host has not acknowledged.
    let open = prepare_fiscal_archive(&run, 1, &store).expect("a batch");
    let receipt = enqueue_fiscal_archive(&mut run, &open, &store).expect("queued");
    run.settle_minute();
    let now = run.time();
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_blocked",
    );
    finalize_fiscal_archive_retention(&mut run, &store, &receipt).expect("finalized");
    run.settle_minute();

    // A horizon time ahead of the boundary that settles it: stale.
    let ahead = SimTime::from_minutes(run.time().as_minutes() + 60);
    let early = prepare_fiscal_archive_horizon(&run, 1, &store, ahead).expect("a horizon batch");
    let receipt = enqueue_fiscal_archive(&mut run, &early, &store).expect("queued");
    run.settle_minute();
    let head = state(&run);
    assert_eq!(head.archive.horizon, None);
    assert_eq!(head.archive.committed_batch_count, 4);
    assert_eq!(
        head.archive.pending_handles[&receipt.retention_handle_id].phase,
        FiscalArchiveRetentionPhaseV1::RejectedStale
    );
    // Its stale receipt and handle block the next horizon until
    // acknowledged.
    let now = run.time();
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_blocked",
    );
    finalize_fiscal_archive_retention(&mut run, &store, &receipt).expect("finalized");
    run.settle_minute();

    let now = run.time();
    let horizon = archive_horizon(&mut run, &store);
    // The same horizon time again would not move the base.
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_unmoved",
    );
    assert_eq!(state(&run).archive.horizon, horizon.directory.horizon);
}

/// A8. A root activated with an archive head archived before the limit
/// applied holds no stamp for those commits. A horizon cannot move until a
/// stamped commit settled before its horizon time; the base is then a
/// stamped commit, and the unstamped ones leave only behind it.
#[test]
fn a_migrated_head_leaves_only_behind_a_stamped_base() {
    let fixture = Fixture::new();
    let store = SweepStore::default();
    let mut unlimited = compact(&fixture, scope_books(false, 12));
    for _ in 0..3 {
        archive_one(&mut unlimited, &store);
    }
    let mut migrated = state(&unlimited);
    assert!(migrated.archive.commit_stamps.is_empty());
    migrated.root.archive_horizon_min_age = Some(min_age());
    let mut run = compact(&fixture, scenario_from_state(migrated));
    assert_eq!(state(&run).archive.committed_batch_count, 3);

    // However old the unstamped commits are, nothing moves the base yet.
    let far = SimTime::from_minutes(run.time().as_minutes() + 600);
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, far),
        "archive_horizon_unmoved",
    );
    archive_one(&mut run, &store);
    assert_eq!(
        state(&run).archive.commit_stamps.keys().collect::<Vec<_>>(),
        [&4]
    );
    // The one stamped commit is the head; a horizon time before it still
    // leaves nothing to cut.
    let now = run.time();
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_unmoved",
    );
    for _ in 0..3 {
        archive_one(&mut run, &store);
    }
    let prepared = archive_horizon(&mut run, &store);
    let horizon = prepared.directory.horizon.expect("a horizon");
    assert!(horizon.base_revision >= 4, "the base is a stamped commit");
    assert!(
        state(&run)
            .archive
            .commit_stamps
            .contains_key(&horizon.base_revision)
    );
    assert!(sweep(&run, &store, &[]) > 0);
    let head = state(&run);
    audit_fiscal_archive(&store, &head).expect("the archive audits");
    assert_eq!(
        u64::try_from(store.count(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)).unwrap(),
        head.archive.committed_batch_count - horizon.base_revision + 1
    );
    assert_eq!(lookup(&run, &store, &book_key(0, 0)), behind(&run));
}

/// A head's horizon dating must be what applied commits leave. The state
/// validation that activation runs refuses stamps or a horizon with the
/// limit unset, a stamp past the head, decreasing stamp times, and a
/// horizon whose base stamp, base directory, or time disagree; a run whose
/// initial root drops the limit under a stamped head is refused at
/// activation. A forged but consistent dating is not caught: activation
/// sees the same records on a new run and on a restore.
#[test]
#[allow(clippy::too_many_lines)]
fn an_inconsistent_horizon_dating_is_refused() {
    let fixture = Fixture::new();
    let compiled = catalog();
    let mut run = compact(&fixture, scope_books(true, 12));
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    archive_horizon(&mut run, &store);
    archive_one(&mut run, &store);
    let valid = state(&run);
    valid.validate(&compiled).expect("the run's own dating");
    let horizon = valid.archive.horizon.clone().expect("a horizon");
    let base = horizon.base_revision;
    assert!(valid.archive.commit_stamps.len() >= 2);

    let refused = |label: &str, edit: &dyn Fn(&mut FiscalState)| {
        let mut forged = valid.clone();
        edit(&mut forged);
        assert!(forged.validate(&compiled).is_err(), "{label} is accepted");
    };
    refused("stamps with the limit unset", &|state| {
        state.root.archive_horizon_min_age = None;
    });
    refused("a horizon with no stamps", &|state| {
        state.archive.commit_stamps.clear();
    });
    refused("a stamp past the head", &|state| {
        let head = state.archive.committed_batch_count;
        let at = state
            .archive
            .commit_stamps
            .values()
            .last()
            .expect("a stamp")
            .at;
        state.archive.commit_stamps.insert(
            head + 1,
            FiscalArchiveCommitStampV1 {
                at,
                directory_root: state.archive.directory_root.clone().expect("a head"),
            },
        );
    });
    refused("decreasing stamp times", &|state| {
        let first = state.archive.commit_stamps[&base].at;
        let last = state
            .archive
            .commit_stamps
            .values_mut()
            .next_back()
            .expect("a stamp");
        last.at = SimTime::from_minutes(first.as_minutes() - 1);
    });
    refused("a base that is not the first stamp", &|state| {
        state.archive.commit_stamps.remove(&base);
    });
    refused("a base directory that differs from its stamp", &|state| {
        let head = state.archive.directory_root.clone().expect("a head");
        state.archive.horizon.as_mut().expect("a horizon").base_root = head;
    });
    refused("a base stamped at its horizon time", &|state| {
        let at = state.archive.commit_stamps[&base].at;
        state.archive.horizon.as_mut().expect("a horizon").before = at;
    });
    // Review C9: what apply never leaves.
    refused("a stamp after the base before the horizon time", &|state| {
        let at = state.archive.commit_stamps[&base].at;
        state
            .archive
            .commit_stamps
            .range_mut(base + 1..)
            .next()
            .expect("a stamp after the base")
            .1
            .at = at;
    });
    refused("a base at the head", &|state| {
        let head = state.archive.committed_batch_count;
        let root = state.archive.directory_root.clone().expect("a head");
        let at = state
            .archive
            .commit_stamps
            .values()
            .next_back()
            .expect("a stamp")
            .at;
        state.archive.commit_stamps = BTreeMap::from([(
            head,
            FiscalArchiveCommitStampV1 {
                at,
                directory_root: root.clone(),
            },
        )]);
        state.archive.horizon = Some(FiscalArchiveHorizonV1 {
            before: SimTime::from_minutes(at.as_minutes() + 1),
            base_root: root,
            base_revision: head,
        });
    });
    let mut unhorizoned = valid.clone();
    unhorizoned.archive.horizon = None;
    unhorizoned
        .validate(&compiled)
        .expect("stamps without a horizon, as before the first one applies");
    refused("a stamp at revision 0", &|state| {
        state.archive.horizon = None;
        let at = state.archive.commit_stamps[&base].at;
        state.archive.commit_stamps.insert(
            0,
            FiscalArchiveCommitStampV1 {
                at,
                directory_root: state.archive.directory_root.clone().expect("a head"),
            },
        );
    });

    // Through activation: the run's own records start a run; with the
    // root's limit dropped, they are refused.
    let records = valid
        .clone()
        .into_records(&compiled)
        .expect("the run's records");
    let catalog_record = || catalog().into_record().expect("the catalog record");
    fixture
        .try_runtime(scenario_from_records(catalog_record(), records.clone()))
        .expect("a stamped head with its limit starts a run");
    let mut forged = records;
    for record in &mut forged {
        if record.reference.kind.matches_type::<FiscalRootRecord>() {
            record
                .payload
                .as_object_mut()
                .expect("a root object")
                .remove("archive_horizon_min_age");
        }
    }
    assert!(
        fixture
            .try_runtime(scenario_from_records(catalog_record(), forged))
            .is_err(),
        "a stamped head without its limit is refused at activation"
    );
}

/// Renews the auditor's commission on a compact run and closes a book of
/// `cycle` in `scope` whose one assessment cites the renewed version as its
/// quote.
fn close_quoted_book(run: &mut CompactedCanwu, scope: &str, cycle: &str) -> DomainRecordVersionRef {
    run.enqueue_plugin_ingress(renewal_at(run.time(), AUDITOR_COMMISSION))
        .expect("commission renewal ingress");
    run.settle_minute();
    let quote = current_commission(&*run, AUDITOR_COMMISSION);
    let by_principal = |draft: Draft| vec![(PRINCIPAL, draft)];
    submit_sealed(
        run,
        by_principal(draft(
            "quoted",
            TREASURY_AUTHORITY,
            FiscalAction::OpenAssessment {
                assessment_id: "quoted.assessment".to_owned(),
                rule_id: RULE.to_owned(),
                scope_binding_id: scope.to_owned(),
                accounting_cycle_id: cycle.to_owned(),
                quantity: 100,
                unit: "grain".to_owned(),
                payment_form: FiscalPaymentForm::Grain,
                commutation_quote: Some(quote.clone()),
            },
        )),
    );
    submit_sealed(
        run,
        by_principal(support::close("quoted.close", scope, cycle)),
    );
    for action in ["quoted", "quoted.close"] {
        assert_eq!(
            outcome(run, action).disposition,
            FiscalActionDisposition::Applied,
            "{action}"
        );
    }
    quote
}

/// F9. A horizon commit with a book limit of 0 archives only the receipt of
/// the commit before, so a first closed book citing evidence newer than the
/// last seal, which refuses every ordinary batch, cannot hold it back. An
/// ordinary batch still refuses a limit of 0.
#[test]
fn a_receipt_only_horizon_needs_no_books() {
    let fixture = Fixture::new();
    let mut run = compact(
        &fixture,
        books(
            true,
            &(0..8).map(|cycle| (1, cycle, 10)).collect::<Vec<_>>(),
        ),
    );
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    seal(&mut run, &MemoryEvidenceArchive::default());
    close_quoted_book(&mut run, &treasury_scope(0), "2030");
    let unsealed = FiscalArchiveError::UnsealedCitations {
        scope_binding_id: treasury_scope(0),
        accounting_cycle_id: "2030".to_owned(),
    };
    assert_eq!(
        prepare_fiscal_archive(&run, 1, &store).expect_err("the quote is newer than the seal"),
        unsealed
    );
    assert!(matches!(
        prepare_fiscal_archive(&run, 0, &store),
        Err(FiscalArchiveError::Mismatch(_))
    ));
    let now = run.time();
    assert_eq!(
        prepare_fiscal_archive_horizon(&run, 1, &store, now)
            .expect_err("a horizon that selects the book"),
        unsealed
    );
    let archived = state(&run).archive.archived_book_count;
    let prepared =
        prepare_fiscal_archive_horizon(&run, 0, &store, now).expect("a receipt-only horizon");
    assert!(prepared.selected_books.is_empty());
    assert_eq!(prepared.selected_receipts.len(), 1);
    commit(&mut run, &store, &prepared);
    let head = state(&run);
    assert_eq!(head.archive.horizon, prepared.directory.horizon);
    assert_eq!(head.archive.archived_book_count, archived);
    assert!(
        head.books()
            .any(|(_, book)| book.accounting_cycle_id == "2030")
    );
    assert!(sweep(&run, &store, &[]) > 0);
    audit_fiscal_archive(&store, &head).expect("the archive audits");
}

/// A batch prepared from the same root as a horizon commit and admitted
/// after it settles stale. Its directory names the old chain; the sweep
/// keeps its objects until its handle is acknowledged, then drops them, and
/// the store holds exactly the window again (review C1).
#[test]
fn a_batch_settled_stale_beside_a_horizon_is_kept_until_acknowledged() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 16));
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(&mut run, &store);
    }
    let now = run.time();
    let horizon = prepare_fiscal_archive_horizon(&run, 1, &store, now).expect("a horizon batch");
    let stale = prepare_fiscal_archive(&run, 1, &store).expect("a batch");
    let horizon_receipt = enqueue_fiscal_archive(&mut run, &horizon, &store).expect("queued");
    let stale_receipt = enqueue_fiscal_archive(&mut run, &stale, &store).expect("queued");
    run.settle_minute();
    assert_eq!(
        state(&run).archive.pending_handles[&stale_receipt.retention_handle_id].phase,
        FiscalArchiveRetentionPhaseV1::RejectedStale
    );
    finalize_fiscal_archive_retention(&mut run, &store, &horizon_receipt).expect("finalized");
    run.settle_minute();

    sweep(&run, &store, &[]);
    for (namespace, ids) in &stale.retention.object_ids {
        for id in ids {
            assert!(
                store.has(namespace, id),
                "the stale batch keeps {namespace} {id}"
            );
        }
    }
    audit_fiscal_archive(&store, &state(&run)).expect("the archive audits");
    let now = run.time();
    assert_refused(
        prepare_fiscal_archive_horizon(&run, 1, &store, now),
        "archive_horizon_blocked",
    );

    finalize_fiscal_archive_retention(&mut run, &store, &stale_receipt).expect("finalized");
    run.settle_minute();
    assert!(sweep(&run, &store, &[]) > 0);
    assert!(!store.has(
        FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
        &stale.directory.id
    ));
    let window = |run: &CompactedCanwu| {
        let head = state(run);
        head.archive.committed_batch_count - head.archive.horizon.expect("a horizon").base_revision
            + 1
    };
    let directories =
        || u64::try_from(store.count(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)).unwrap();
    assert_eq!(directories(), window(&run));
    assert_store_is_window(&store, &state(&run), "after the acknowledgement");
    let levelled = store.measure().1;

    for _ in 0..3 {
        archive_one(&mut run, &store);
    }
    archive_horizon(&mut run, &store);
    assert!(sweep(&run, &store, &[]) > 0);
    assert_eq!(directories(), window(&run));
    assert_store_is_window(&store, &state(&run), "after the next horizon");
    let again = store.measure().1;
    assert!(
        again * 2 <= levelled * 3,
        "{again} bytes against {levelled}"
    );
    audit_fiscal_archive(&store, &state(&run)).expect("the archive audits");
}

/// In a sparse archive every commit settled before the horizon time: the
/// base is the previous head, never the horizon commit itself, and the
/// window holds the two.
#[test]
fn the_horizon_base_is_never_the_horizon_commit() {
    let fixture = Fixture::new();
    let mut run = compact(&fixture, scope_books(true, 8));
    let store = SweepStore::default();
    for _ in 0..2 {
        archive_one(&mut run, &store);
    }
    let previous_head = state(&run).archive.directory_root.expect("a head");
    run.advance_canonical(SimDuration::minutes(60))
        .expect("a quiet hour");
    let prepared = archive_horizon(&mut run, &store);
    let horizon = prepared.directory.horizon.expect("a horizon");
    assert_eq!(horizon.base_revision, 2);
    assert_eq!(horizon.base_root, previous_head);
    assert_ne!(horizon.base_root, prepared.directory.id);
    assert!(sweep(&run, &store, &[]) > 0);
    assert_eq!(store.count(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE), 2);
    audit_fiscal_archive(&store, &state(&run)).expect("the archive audits");
    assert_eq!(lookup(&run, &store, &book_key(0, 0)), behind(&run));
}

/// Five commits, a horizon commit, and one more, into a store of its own.
fn work<R: Run>(run: &mut R) -> SweepStore {
    let store = SweepStore::default();
    for _ in 0..5 {
        archive_one(run, &store);
    }
    archive_horizon(run, &store);
    archive_one(run, &store);
    store
}

/// A compacted run that seals, archives, and moves the horizon settles
/// exactly as its unsealed fork, and the exact replay of its sealed
/// segments reproduces the fork.
#[test]
fn exact_replay_of_a_sealed_run_with_a_horizon_commit() {
    let fixture = Fixture::new();
    let plugins = fixture.plugins();
    let mut base = fixture.runtime(scope_books(true, 12));
    base.settle_minute();
    // Nothing is due in the quiet minute, so it settles no boundary; the
    // first seal needs settled evidence to take, which a quiet boundary is.
    base.settle_boundary(BoundaryRequest::at(base.time()))
        .expect("a quiet boundary");
    let mut unsealed = base.fork();
    let mut sealed = base.into_compacted().expect("compact interface");
    let evidence = MemoryEvidenceArchive::default();
    let first = seal(&mut sealed, &evidence);

    let unsealed_store = work(&mut unsealed);
    let sealed_store = work(&mut sealed);
    assert_eq!(state(&sealed), state(&unsealed));
    assert!(state(&sealed).archive.horizon.is_some());
    assert_eq!(sealed.checkpoint_hash(), unsealed.checkpoint_hash());
    assert_eq!(
        sealed_store.ids(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE),
        unsealed_store.ids(FISCAL_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
    );

    let second = seal(&mut sealed, &evidence);
    let journal = sealed
        .replay_journal_with_segments(vec![first, second])
        .expect("an exact replay journal");
    let replayed = Canwu::replay_from_journal(&plugins, &journal).expect("the sealed run replays");
    assert_eq!(replayed.snapshot(), unsealed.snapshot());
    fixture.assert_restore_and_replay(&unsealed);
}
