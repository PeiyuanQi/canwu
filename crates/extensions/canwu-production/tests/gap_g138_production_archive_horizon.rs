//! G-138 step A: the production archive horizon.
//!
//! A production root that sets `archive_horizon_min_age` stamps applied
//! archive commits with their settlement time (at most 64 stamps per minimum
//! age). A horizon commit
//! ([`ProductionState::prepare_production_archive_horizon`]) moves the
//! archive's base to the newest commit stamped before
//! `now − archive_horizon_min_age`, and its lookup index covers the commits
//! from the base on. Once it applied, the reachability manifest stops at the
//! base, so a sweep deletes the commits behind it and the store levels off.
//! Lookups behind the base answer `BehindHorizon`; a save whose own base lies
//! below the store's sweep floor is refused at load with
//! `ArchiveBehindHorizon`. Without the opt-in nothing changes.
//!
//! The tests run on compacted runs, with `&()` as the decision provider and
//! an empty page-retention ledger, as a continuation-only host builds its
//! manifest; the replay test also uses a full run. No test here has been run
//! by its author (the package rules forbid it).

#![allow(clippy::trivially_copy_pass_by_ref)]

mod support;

use canwu_api::{
    ArchiveSweepFloorV1, ArchiveSweepHandle, ArchivedRecordV1, Canwu, CanwuRun, CompactedCanwu,
    ErrorCode, PluginArchiveObjectProvider, SimDuration, SimTime, SimulationPlugin,
    StatePageRetentionLedger, archive_sweep_keep_set,
};
use canwu_production::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};
use support::*;

/// The minimum age of the opted-in roots: four two-minute commits.
const AGE_MINUTES: i64 = 8;

/// Executions plus the head receipt each ordinary commit archives.
const PER_COMMIT: usize = 9;

/// The namespaces of the production archive.
const NAMESPACES: [&str; 5] = [
    PRODUCTION_ARCHIVE_BLOB_NAMESPACE,
    PRODUCTION_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
];

fn opted_in(executions: usize, age_minutes: i64) -> ProductionState {
    let mut state = settled_state(executions);
    state.limits.archive_horizon_min_age = Some(SimDuration::minutes(age_minutes));
    state.validate().expect("the opted-in root validates");
    state
}

fn compact(state: ProductionState, archive: &TestArchive) -> CompactedCanwu {
    runtime(&ProductionPlugin, state, archive)
        .into_compacted()
        .expect("compact interface")
}

/// A run the tests drive: a full run or a compacted one.
trait Run: CanwuRun {
    fn minutes(&mut self, minutes: i64);
}

impl Run for Canwu {
    fn minutes(&mut self, minutes: i64) {
        self.advance_canonical(SimDuration::minutes(minutes))
            .expect("boundaries");
    }
}

impl Run for CompactedCanwu {
    fn minutes(&mut self, minutes: i64) {
        self.advance_canonical(SimDuration::minutes(minutes))
            .expect("compact boundaries");
    }
}

fn state<R: CanwuRun + ?Sized>(run: &R) -> ProductionState {
    production_root_state(run, None)
        .expect("production state")
        .expect("a production root")
}

/// An independent copy of a store, so each copy of a run sweeps its own.
fn deep_copy(archive: &TestArchive) -> TestArchive {
    TestArchive {
        objects: Arc::new(RwLock::new(archive.objects.read().unwrap().clone())),
        retention: Arc::new(RwLock::new(archive.retention.read().unwrap().clone())),
    }
}

/// Every production archive object, by namespace, with its bytes.
fn production_objects(archive: &TestArchive) -> BTreeMap<(String, String), Vec<u8>> {
    archive
        .objects
        .read()
        .unwrap()
        .iter()
        .filter(|((namespace, _), _)| NAMESPACES.contains(&namespace.as_str()))
        .map(|(key, bytes)| (key.clone(), bytes.clone()))
        .collect()
}

/// The store's production object count and bytes.
fn measure(archive: &TestArchive) -> (usize, usize) {
    let objects = production_objects(archive);
    (objects.len(), objects.values().map(Vec::len).sum())
}

fn lookup_pages(archive: &TestArchive) -> BTreeMap<String, Vec<u8>> {
    production_objects(archive)
        .into_iter()
        .filter(|((namespace, _), _)| namespace == PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE)
        .map(|((_, id), bytes)| (id, bytes))
        .collect()
}

/// The production objects the run's reachability manifest marks.
fn marked(run: &CompactedCanwu, archive: &TestArchive) -> BTreeMap<String, BTreeSet<String>> {
    run.manifest(archive)
}

/// The reachability manifest of either run handle, as a continuation-only
/// host builds it.
trait Manifest {
    fn manifest(&self, archive: &TestArchive) -> BTreeMap<String, BTreeSet<String>> {
        self.keep(archive, &[])
    }

    fn keep(
        &self,
        archive: &TestArchive,
        handles: &[ArchiveSweepHandle],
    ) -> BTreeMap<String, BTreeSet<String>>;
}

impl Manifest for CompactedCanwu {
    fn keep(
        &self,
        archive: &TestArchive,
        handles: &[ArchiveSweepHandle],
    ) -> BTreeMap<String, BTreeSet<String>> {
        let provider: &dyn PluginArchiveObjectProvider = archive;
        let manifest = self
            .archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), provider)
            .expect("a reachability manifest");
        archive_sweep_keep_set(&manifest, handles).expect("a keep set")
    }
}

/// Deletes every production object the run's manifest and `handles` do not
/// keep, as the host's sweep does, and returns how many.
fn sweep(run: &CompactedCanwu, archive: &TestArchive, handles: &[ArchiveSweepHandle]) -> usize {
    let keep = run.keep(archive, handles);
    delete_unkept(archive, &keep)
}

/// Deletes every production object `keep` does not hold, and returns how
/// many.
fn delete_unkept(archive: &TestArchive, keep: &BTreeMap<String, BTreeSet<String>>) -> usize {
    let mut objects = archive.objects.write().unwrap();
    let before = objects.len();
    objects.retain(|(namespace, id), _| {
        !NAMESPACES.contains(&namespace.as_str())
            || keep.get(namespace).is_some_and(|ids| ids.contains(id))
    });
    before - objects.len()
}

/// The union of keep sets, as a host merges the durable save's manifest
/// with the live run's.
fn union(sets: &[&BTreeMap<String, BTreeSet<String>>]) -> BTreeMap<String, BTreeSet<String>> {
    let mut merged = BTreeMap::<String, BTreeSet<String>>::new();
    for set in sets {
        for (namespace, ids) in *set {
            merged
                .entry(namespace.clone())
                .or_default()
                .extend(ids.iter().cloned());
        }
    }
    merged
}

/// The production store's lookup pages seen through the resource lookup
/// format, which names its own namespace.
struct ProductionPageView<'a>(&'a TestArchive);

impl canwu_resource::ResourceArchiveStore for ProductionPageView<'_> {
    fn store_resource_archive_object(
        &self,
        _namespace: &str,
        _object_id: &str,
        _bytes: &[u8],
    ) -> Result<(), canwu_resource::ResourceError> {
        unreachable!("the page view is read-only")
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_resource::ResourceError> {
        assert_eq!(
            namespace,
            canwu_resource::RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE
        );
        Ok(self
            .0
            .objects
            .read()
            .unwrap()
            .get(&(
                PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned(),
                object_id.to_owned(),
            ))
            .cloned())
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &canwu_resource::ResourceArchiveRetentionHandleV1,
    ) -> Result<(), canwu_resource::ResourceError> {
        unreachable!("the page view keeps no retention")
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: canwu_resource::ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), canwu_resource::ResourceError> {
        unreachable!("the page view keeps no retention")
    }
}

/// What a store levelled at `head`'s horizon must hold, from the window's
/// own directories: the directories from the head back to the base; their
/// blobs, membership pages and temporal pages; and the pages of the head's
/// lookup index (G-138 review C1). Assumes no handle is open.
fn window_objects(archive: &TestArchive, head: &ProductionState) -> BTreeSet<(String, String)> {
    let horizon = head.archive.horizon.as_ref().expect("a horizon");
    let mut expected = BTreeSet::new();
    let mut next = head.archive.directory_root.clone();
    let mut head_lookup_root = None;
    while let Some(root) = next {
        let bytes = archive
            .objects
            .read()
            .unwrap()
            .get(&(
                PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
                root.clone(),
            ))
            .cloned()
            .expect("a window directory");
        let directory: ProductionArchiveIndexDirectoryV1 =
            serde_json::from_slice(&bytes).expect("a directory decodes");
        head_lookup_root.get_or_insert_with(|| directory.lookup_root.clone());
        for (namespace, ids) in [
            (PRODUCTION_ARCHIVE_BLOB_NAMESPACE, &directory.blob_ids),
            (
                PRODUCTION_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
                &directory.membership_pages,
            ),
            (
                PRODUCTION_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
                &directory.temporal_pages,
            ),
        ] {
            for id in ids {
                expected.insert((namespace.to_owned(), id.clone()));
            }
        }
        expected.insert((
            PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
            root.clone(),
        ));
        next = if root == horizon.base_root {
            None
        } else {
            directory.previous_root
        };
    }
    let mut pages = BTreeSet::new();
    canwu_resource::collect_resource_archive_lookup_pages(
        &ProductionPageView(archive),
        &head_lookup_root.expect("a head directory"),
        "",
        true,
        &mut pages,
    )
    .expect("the head's lookup index is whole");
    for page in pages {
        expected.insert((PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned(), page));
    }
    expected
}

/// Queues `prepared`, settles it, acknowledges its handle, and settles the
/// acknowledgement: two minutes.
fn commit<R: Run>(
    run: &mut R,
    archive: &TestArchive,
    prepared: &PreparedProductionArchiveBatchV1,
) -> ProductionArchiveIngressReceiptV1 {
    let receipt = enqueue_production_archive(run, prepared, archive).expect("the commit is queued");
    run.minutes(1);
    finalize_production_archive_retention(run, archive, &receipt).expect("finalized");
    run.minutes(1);
    receipt
}

/// An ordinary commit of `limit` candidates.
fn archive<R: Run>(
    run: &mut R,
    archive: &TestArchive,
    limit: usize,
) -> PreparedProductionArchiveBatchV1 {
    let prepared = state(&*run)
        .prepare_production_archive(limit, archive)
        .expect("an archive batch");
    commit(run, archive, &prepared);
    prepared
}

/// A horizon commit of `limit` candidates prepared now, which must apply.
fn horizon<R: Run>(
    run: &mut R,
    archive: &TestArchive,
    limit: usize,
) -> PreparedProductionArchiveBatchV1 {
    let now = run.time();
    let prepared = state(&*run)
        .prepare_production_archive_horizon(limit, archive, now)
        .expect("a horizon batch");
    assert!(prepared.directory.horizon.is_some());
    commit(run, archive, &prepared);
    let head = state(&*run);
    assert_eq!(head.archive.horizon, prepared.directory.horizon);
    assert!(head.archive.pending_handles.is_empty());
    prepared
}

fn execution_key(id: &ProductionExecutionId) -> ProductionTerminalArchiveKeyV1 {
    ProductionTerminalArchiveKeyV1::Execution(id.clone())
}

fn lookup<R: CanwuRun>(
    run: &R,
    archive: &TestArchive,
    key: &ProductionTerminalArchiveKeyV1,
) -> ArchivedRecordV1<ProductionArchivedRecordV1> {
    archived_production_terminal_record(&state(run), archive, key).expect("an archive lookup")
}

fn assert_refused(
    result: Result<PreparedProductionArchiveBatchV1, canwu_api::CanwuError>,
    code: &str,
) {
    match result {
        Err(error)
            if error.code == ErrorCode::ValueOutOfRange && error.message.starts_with(code) => {}
        Err(other) => panic!("expected {code}, got {other:?}"),
        Ok(_) => panic!("expected {code}, got a batch"),
    }
}

/// A1. Warm-up commits, one of them beside a batch that settles stale and is
/// acknowledged late, then rounds of three ordinary commits and a horizon
/// commit, eight minutes a round (one minimum age), each followed by a
/// sweep. Every round's horizon moves the base, to the previous round's
/// last ordinary commit from round 1 on (review r2 C12: back-to-back
/// horizon commits cannot move it). After every sweep the store holds exactly the
/// window: its directories from the head back to the base, their blobs,
/// membership and temporal pages, and the pages of the head's lookup index
/// (review C1; the number of lookup pages follows the trie's shape over the
/// window's keys, so no count bound is put on it). From round 1, whose base
/// is a round commit, the window keeps its length and the store's bytes
/// stay within half again of round 1's, a loose bound that only a growing
/// store breaks.
#[test]
fn the_archive_store_levels_off_past_the_horizon() {
    let store = TestArchive::default();
    // Four commits a round of at most eight executions each, for twelve
    // rounds, after the warm-up.
    let mut run = compact(opted_in(600, AGE_MINUTES), &store);
    archive(&mut run, &store, PER_COMMIT);
    archive(&mut run, &store, PER_COMMIT);

    // A stale batch beside an applied one, acknowledged two commits late.
    let hot = state(&run);
    let applied = hot
        .prepare_production_archive(PER_COMMIT, &store)
        .expect("a batch");
    let stale = hot.prepare_production_archive(5, &store).expect("a batch");
    let applied_receipt = enqueue_production_archive(&mut run, &applied, &store).expect("queued");
    let stale_receipt = enqueue_production_archive(&mut run, &stale, &store).expect("queued");
    run.minutes(1);
    finalize_production_archive_retention(&mut run, &store, &applied_receipt).expect("finalized");
    run.minutes(1);
    assert_eq!(
        state(&run).archive.pending_handles[&stale_receipt.retention_handle_id].phase,
        ProductionArchiveRetentionPhaseV1::RejectedStale
    );
    archive(&mut run, &store, PER_COMMIT);
    archive(&mut run, &store, PER_COMMIT);
    run.minutes(AGE_MINUTES);
    let now = run.time();
    assert_refused(
        state(&run).prepare_production_archive_horizon(PER_COMMIT, &store, now),
        "archive_horizon_blocked",
    );
    finalize_production_archive_retention(&mut run, &store, &stale_receipt).expect("late ack");
    run.minutes(1);

    let mut measured = Vec::new();
    let mut previous_base = 1;
    for round in 0..12 {
        for _ in 0..3 {
            archive(&mut run, &store, PER_COMMIT);
        }
        horizon(&mut run, &store, PER_COMMIT);
        let deleted = sweep(&run, &store, &[]);
        if round > 0 {
            assert!(deleted > 0, "round {round}: the sweep deletes what left");
        }
        let head = state(&run);
        let horizon = head.archive.horizon.clone().expect("a horizon");
        assert!(
            horizon.base_revision > previous_base,
            "round {round}: the base moves past {previous_base}"
        );
        previous_base = horizon.base_revision;
        let window = head.archive.committed_batch_count - horizon.base_revision + 1;
        validate_production_archive(&store, &head).expect("the window audits after the sweep");
        assert_eq!(
            store
                .ids(PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
                .len() as u64,
            window,
            "round {round}: the store holds exactly the window's directories"
        );
        let stored: BTreeSet<(String, String)> = production_objects(&store).into_keys().collect();
        assert_eq!(
            stored,
            window_objects(&store, &head),
            "round {round}: the store holds exactly the window's objects"
        );
        measured.push((window, measure(&store).1));
    }
    let (window, bytes) = measured[1];
    for (round, (later_window, later_bytes)) in measured.iter().enumerate().skip(2) {
        assert_eq!(
            *later_window, window,
            "round {round}: the window keeps its length"
        );
        assert!(
            *later_bytes * 2 <= bytes * 3,
            "round {round}: {later_bytes} bytes against {bytes}"
        );
    }
}

/// A2 (production). Archived identities behind the horizon stay
/// unavailable and are never reused: before any horizon a key never archived
/// is `Absent`; after one, a key behind the base and a key never archived are
/// both `BehindHorizon` with the horizon's time and base, a key in the window
/// is `Found`, and receipt identities keep counting past the swept ones.
#[test]
fn production_identities_behind_the_horizon_stay_unavailable_and_unique() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(60, AGE_MINUTES), &store);
    let never = execution_key(
        &ProductionExecutionId::new("production:execution:never-archived").expect("ID"),
    );
    assert_eq!(lookup(&run, &store, &never), ArchivedRecordV1::Absent);
    let first = archive(&mut run, &store, PER_COMMIT);
    let behind = execution_key(&first.selected[0]);
    archive(&mut run, &store, PER_COMMIT);
    archive(&mut run, &store, PER_COMMIT);
    run.minutes(AGE_MINUTES + 2);
    let moved = horizon(&mut run, &store, PER_COMMIT);
    assert!(sweep(&run, &store, &[]) > 0);
    let applied = moved.directory.horizon.clone().expect("a horizon");
    assert!(applied.base_revision > 1);

    let expected = ArchivedRecordV1::BehindHorizon(canwu_api::ArchiveBehindHorizonV1::new(
        applied.before,
        applied.base_revision,
    ));
    assert_eq!(lookup(&run, &store, &behind), expected);
    assert_eq!(lookup(&run, &store, &never), expected);
    match lookup(&run, &store, &execution_key(&moved.selected[0])) {
        ArchivedRecordV1::Found(ProductionArchivedRecordV1::Execution(record)) => {
            assert_eq!(record.key, execution_key(&moved.selected[0]));
        }
        other => panic!("the window's execution did not resolve: {other:?}"),
    }

    let swept_receipts = state(&run).archive.receipt_sequence;
    archive(&mut run, &store, PER_COMMIT);
    let head = state(&run);
    assert!(head.archive.receipt_sequence > swept_receipts);
    for receipt in head.archive.maintenance_receipts.keys() {
        let number = receipt
            .as_str()
            .rsplit(':')
            .next()
            .and_then(|tail| tail.parse::<u64>().ok())
            .expect("a numbered receipt");
        assert!(
            number > swept_receipts,
            "receipt {receipt} reuses a swept identity"
        );
    }
}

/// A3. A horizon commit queued on a sealed copy and on a released copy of
/// one run, each with its own store, survives a sweep through the manifest
/// and the host's `DurableIngress` handle, then applies and audits; the keep
/// set refuses while the handle is `Prepared` or `Verified`.
#[test]
fn the_manifest_covers_queued_commits_on_sealed_and_released_copies() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(60, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    let now = run.time();
    let prepared = state(&run)
        .prepare_production_archive_horizon(PER_COMMIT, &store, now)
        .expect("a horizon batch");
    let receipt = enqueue_production_archive(&mut run, &prepared, &store).expect("queued");
    let handle = |phase| {
        let mut handle = prepared.retention.clone();
        handle.phase = phase;
        handle.sweep_handle()
    };
    let provider: &dyn PluginArchiveObjectProvider = &store;
    let manifest = run
        .archive_reachability_manifest(&[], &StatePageRetentionLedger::default(), &(), provider)
        .expect("a reachability manifest");
    for phase in [
        ProductionArchiveRetentionPhaseV1::Prepared,
        ProductionArchiveRetentionPhaseV1::Verified,
    ] {
        let error = archive_sweep_keep_set(&manifest, &[handle(phase)])
            .expect_err("a batch still being written");
        assert_eq!(error.code, ErrorCode::ArchiveNotReady);
    }

    let _sealed = run.seal_evidence().expect("the run seals");
    let mut released = run.fork();
    let _released = released
        .release_evidence()
        .expect("the fork releases its evidence");
    for (mut copy, copy_store) in [(run, deep_copy(&store)), (released, deep_copy(&store))] {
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
            &[handle(ProductionArchiveRetentionPhaseV1::DurableIngress)],
        );
        copy.minutes(1);
        finalize_production_archive_retention(&mut copy, &copy_store, &receipt).expect("finalized");
        copy.minutes(1);
        let head = state(&copy);
        assert_eq!(head.archive.horizon, prepared.directory.horizon);
        validate_production_archive(&copy_store, &head).expect("the queued commit settled whole");
        assert!(sweep(&copy, &copy_store, &[]) > 0);
        validate_production_archive(&copy_store, &head)
            .expect("the archive audits after the sweep");
    }
}

/// Writes to the engine's store and to the F372 host's store; reads from
/// the host's, which must hold everything a live run reads.
struct Tee<'a> {
    engine: &'a TestArchive,
    host: &'a TestArchive,
}

impl ProductionArchiveStore for Tee<'_> {
    fn store_production_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), canwu_api::CanwuError> {
        self.engine
            .store_production_archive_object(namespace, object_id, bytes)?;
        self.host
            .store_production_archive_object(namespace, object_id, bytes)
    }

    fn load_production_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_api::CanwuError> {
        self.host
            .load_production_archive_object(namespace, object_id)
    }

    fn persist_production_archive_retention(
        &self,
        handle: &ProductionArchiveRetentionHandleV1,
    ) -> Result<(), canwu_api::CanwuError> {
        self.engine.persist_production_archive_retention(handle)?;
        self.host.persist_production_archive_retention(handle)
    }

    fn finalize_production_archive_retention(
        &self,
        handle_id: &str,
        phase: ProductionArchiveRetentionPhaseV1,
    ) -> Result<(), canwu_api::CanwuError> {
        self.engine
            .finalize_production_archive_retention(handle_id, phase)?;
        self.host
            .finalize_production_archive_retention(handle_id, phase)
    }
}

/// The F372 host rule as CM Design ruled it (F4 (a)): on finalizing an
/// applied batch, delete its superseded lookup pages; on finalizing a stale
/// or abandoned batch, delete its lookup pages minus the live ones.
fn f372_drop(
    run: &CompactedCanwu,
    host: &TestArchive,
    batch: &PreparedProductionArchiveBatchV1,
    phase: ProductionArchiveRetentionPhaseV1,
) {
    let dropped: BTreeSet<String> = if phase == ProductionArchiveRetentionPhaseV1::Committed {
        batch.superseded_lookup_pages.clone()
    } else {
        let live =
            live_production_archive_lookup_pages(&state(run), host, std::iter::empty::<&str>())
                .expect("the live index");
        batch
            .lookup_pages
            .keys()
            .filter(|page| !live.contains(*page))
            .cloned()
            .collect()
    };
    for page in dropped {
        host.remove(PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE, &page);
    }
}

/// A4. The engine's sweep leaves exactly the lookup pages the F372 host
/// rule leaves, byte for byte, over a run with ordinary commits, a stale
/// batch, an abandoned batch, and a horizon commit, once every handle is
/// acknowledged.
#[test]
fn engine_marking_agrees_with_host_superseded_drops() {
    let engine = TestArchive::default();
    let host = TestArchive::default();
    let tee = Tee {
        engine: &engine,
        host: &host,
    };
    let mut run = compact(opted_in(80, AGE_MINUTES), &engine);
    let mut abandoned = Vec::new();
    let ordinary = |run: &mut CompactedCanwu, limit| {
        let prepared = state(&*run)
            .prepare_production_archive(limit, &tee)
            .expect("a batch");
        let receipt = enqueue_production_archive(run, &prepared, &tee).expect("queued");
        run.minutes(1);
        finalize_production_archive_retention(run, &tee, &receipt).expect("finalized");
        f372_drop(
            run,
            &host,
            &prepared,
            ProductionArchiveRetentionPhaseV1::Committed,
        );
        run.minutes(1);
    };
    for _ in 0..3 {
        ordinary(&mut run, PER_COMMIT);
    }

    // A stale batch beside an applied one.
    let source = state(&run);
    let winner = source
        .prepare_production_archive(PER_COMMIT, &tee)
        .expect("a batch");
    let loser = source.prepare_production_archive(4, &tee).expect("a batch");
    let winner_receipt = enqueue_production_archive(&mut run, &winner, &tee).expect("queued");
    let loser_receipt = enqueue_production_archive(&mut run, &loser, &tee).expect("queued");
    run.minutes(1);
    finalize_production_archive_retention(&mut run, &tee, &winner_receipt).expect("finalized");
    f372_drop(
        &run,
        &host,
        &winner,
        ProductionArchiveRetentionPhaseV1::Committed,
    );
    finalize_production_archive_retention(&mut run, &tee, &loser_receipt).expect("finalized");
    f372_drop(
        &run,
        &host,
        &loser,
        ProductionArchiveRetentionPhaseV1::RejectedStale,
    );
    run.minutes(1);

    // An abandoned batch: stored and verified, never queued.
    let lost = state(&run)
        .prepare_production_archive(6, &tee)
        .expect("a batch");
    let verified = lost.store_and_verify(&tee).expect("stored");
    tee.finalize_production_archive_retention(
        &verified.retention.handle_id,
        ProductionArchiveRetentionPhaseV1::Abandoned,
    )
    .expect("abandoned");
    f372_drop(
        &run,
        &host,
        &lost,
        ProductionArchiveRetentionPhaseV1::Abandoned,
    );
    let mut lost_handle = verified.retention.clone();
    lost_handle.phase = ProductionArchiveRetentionPhaseV1::Abandoned;
    abandoned.push(lost_handle.sweep_handle());

    ordinary(&mut run, PER_COMMIT);
    run.minutes(AGE_MINUTES);
    let now = run.time();
    let moved = state(&run)
        .prepare_production_archive_horizon(PER_COMMIT, &tee, now)
        .expect("a horizon batch");
    let receipt = enqueue_production_archive(&mut run, &moved, &tee).expect("queued");
    run.minutes(1);
    finalize_production_archive_retention(&mut run, &tee, &receipt).expect("finalized");
    f372_drop(
        &run,
        &host,
        &moved,
        ProductionArchiveRetentionPhaseV1::Committed,
    );
    run.minutes(1);
    assert!(state(&run).archive.horizon.is_some());
    ordinary(&mut run, PER_COMMIT);

    assert!(sweep(&run, &engine, &abandoned) > 0);
    assert_eq!(
        lookup_pages(&engine),
        lookup_pages(&host),
        "the engine's sweep and the F372 rule leave the same lookup pages"
    );
    validate_production_archive(&engine, &state(&run)).expect("the head's index is whole");
}

/// A5. Last month's save is refused at load once this month's sweep went
/// past its base: the floor written before the sweep lies above the save's
/// own base. The latest save restores, passes the same check, and audits.
#[test]
fn a_restore_after_a_sweep_succeeds() {
    let plugin = ProductionPlugin;
    let store = TestArchive::default();
    let mut run = compact(opted_in(120, AGE_MINUTES), &store);
    let mut floor = ArchiveSweepFloorV1::default();
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
    floor.merge(&production_archive_sweep_floor(&run).expect("a floor"));
    sweep(&run, &store, &[]);
    let (last_month, last_month_hash) = run.continuation_checkpoint().expect("last month's save");

    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
    floor.merge(&production_archive_sweep_floor(&run).expect("a floor"));
    assert_eq!(
        floor.base(&production_archive_floor_key(None)),
        state(&run)
            .archive
            .horizon
            .as_ref()
            .expect("a horizon")
            .base_revision
    );
    assert!(sweep(&run, &store, &[]) > 0);
    let (checkpoint, hash) = run.continuation_checkpoint().expect("this month's save");

    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
            .expect("the save restores");
    assert_eq!(restored.checkpoint_hash(), run.checkpoint_hash());
    check_production_archive_restore(&restored, &store, &floor).expect("the latest save loads");
    validate_production_archive(&store, &state(&restored)).expect("the restored archive audits");

    let old = CompactedCanwu::from_continuation_checkpoint_verified(
        last_month,
        &last_month_hash,
        &plugins,
    )
    .expect("last month's save decodes");
    let error = check_production_archive_restore(&old, &store, &floor)
        .expect_err("last month's save needs swept commits");
    assert_eq!(error.code, ErrorCode::ArchiveBehindHorizon, "{error:?}");
}

/// A5 (review C2). An earlier autosave with the same base as the durable
/// save but an older head is refused at the restore check with
/// `ArchiveBehindHorizon`: the sweep kept the lookup index of the newest
/// head only, so the autosave's index root page is gone, and the check
/// says so at load instead of a later untyped failure.
#[test]
fn an_autosave_with_an_older_head_is_refused_at_the_check() {
    let plugin = ProductionPlugin;
    let store = TestArchive::default();
    let mut run = compact(opted_in(120, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
    archive(&mut run, &store, PER_COMMIT);
    let (autosave, autosave_hash) = run.continuation_checkpoint().expect("an autosave");
    let autosave_head = state(&run);
    archive(&mut run, &store, PER_COMMIT);
    archive(&mut run, &store, PER_COMMIT);
    let (durable, durable_hash) = run.continuation_checkpoint().expect("the durable save");
    assert_eq!(
        state(&run).archive.horizon,
        autosave_head.archive.horizon,
        "both saves share the base"
    );

    let mut floor = ArchiveSweepFloorV1::default();
    let live = production_archive_sweep_floor(&run).expect("a floor");
    floor.merge(&ArchiveSweepFloorV1::lowest([&live]));
    assert!(floor.base(&production_archive_floor_key(None)) > 1);
    assert!(sweep(&run, &store, &[]) > 0);

    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(durable, &durable_hash, &plugins)
            .expect("the durable save restores");
    check_production_archive_restore(&restored, &store, &floor).expect("the durable save loads");
    validate_production_archive(&store, &state(&restored)).expect("the durable save audits");

    let older =
        CompactedCanwu::from_continuation_checkpoint_verified(autosave, &autosave_hash, &plugins)
            .expect("the autosave decodes");
    assert_eq!(state(&older).archive.horizon, autosave_head.archive.horizon);
    let error = check_production_archive_restore(&older, &store, &floor)
        .expect_err("the autosave's lookup index was swept");
    assert_eq!(error.code, ErrorCode::ArchiveBehindHorizon, "{error:?}");
    assert!(
        error.message.contains(&format!(
            "revision {}",
            autosave_head.archive.committed_batch_count
        )),
        "{error:?}"
    );
}

/// A5 (review r2 C15). A save that holds a stale handle the durable save
/// acknowledged, with the same archive head, is refused at the restore
/// check with `ArchiveBehindHorizon`: the sweep dropped the stale batch's
/// directory, which no kept root names. The durable save loads.
#[test]
fn a_save_holding_a_stale_handle_the_durable_save_acknowledged_is_refused() {
    let plugin = ProductionPlugin;
    let store = TestArchive::default();
    let mut run = compact(opted_in(160, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);

    // A stale batch beside an applied one.
    let hot = state(&run);
    let applied = hot
        .prepare_production_archive(PER_COMMIT, &store)
        .expect("a batch");
    let stale = hot.prepare_production_archive(5, &store).expect("a batch");
    let applied_receipt = enqueue_production_archive(&mut run, &applied, &store).expect("queued");
    let stale_receipt = enqueue_production_archive(&mut run, &stale, &store).expect("queued");
    run.minutes(1);
    finalize_production_archive_retention(&mut run, &store, &applied_receipt).expect("finalized");
    run.minutes(1);
    assert_eq!(
        state(&run).archive.pending_handles[&stale_receipt.retention_handle_id].phase,
        ProductionArchiveRetentionPhaseV1::RejectedStale
    );
    let (autosave, autosave_hash) = run.continuation_checkpoint().expect("an autosave");

    finalize_production_archive_retention(&mut run, &store, &stale_receipt).expect("late ack");
    run.minutes(1);
    let (durable, durable_hash) = run.continuation_checkpoint().expect("the durable save");
    let mut floor = ArchiveSweepFloorV1::default();
    floor.merge(&ArchiveSweepFloorV1::lowest([
        &production_archive_sweep_floor(&run).expect("a floor"),
    ]));
    assert!(floor.base(&production_archive_floor_key(None)) > 1);
    sweep(&run, &store, &[]);
    assert!(
        !store
            .ids(PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
            .contains(&stale.directory.id),
        "the acknowledged stale batch's directory leaves"
    );

    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(durable, &durable_hash, &plugins)
            .expect("the durable save restores");
    check_production_archive_restore(&restored, &store, &floor).expect("the durable save loads");
    let older =
        CompactedCanwu::from_continuation_checkpoint_verified(autosave, &autosave_hash, &plugins)
            .expect("the autosave decodes");
    assert_eq!(
        state(&older).archive.directory_root,
        state(&restored).archive.directory_root,
        "both saves share the archive head"
    );
    let error = check_production_archive_restore(&older, &store, &floor)
        .expect_err("the autosave's stale handle names a swept directory");
    assert_eq!(error.code, ErrorCode::ArchiveBehindHorizon, "{error:?}");
    assert!(
        error.message.contains("pending retention handle"),
        "{error:?}"
    );
}

/// A5 (review C3). The durable save D is written, then the live run draws a
/// newer horizon. The sweep keeps the union of D's manifest (built when D
/// was written) and the live run's, under the lowest of D's floor (also
/// taken when D was written) and the live run's floor. D, the newest save,
/// passes the restore check and audits; a save older than D's base is
/// refused. The live run's floor alone would have refused D.
#[test]
fn the_newest_save_loads_after_a_live_horizon_moved_past_its_base() {
    let plugin = ProductionPlugin;
    let store = TestArchive::default();
    let mut run = compact(opted_in(160, AGE_MINUTES), &store);
    let key = production_archive_floor_key(None);
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    let (old, old_hash) = run
        .continuation_checkpoint()
        .expect("a save without a horizon");
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
    let mut floor = ArchiveSweepFloorV1::default();
    floor.merge(&ArchiveSweepFloorV1::lowest([
        &production_archive_sweep_floor(&run).expect("a floor"),
    ]));
    sweep(&run, &store, &[]);
    archive(&mut run, &store, PER_COMMIT);

    // The durable save, with its manifest and floor taken as it is written.
    let (durable, durable_hash) = run.continuation_checkpoint().expect("the durable save");
    let durable_keep = run.manifest(&store);
    let durable_floor = production_archive_sweep_floor(&run).expect("the save's floor");

    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
    let live_floor = production_archive_sweep_floor(&run).expect("the live floor");
    assert!(
        live_floor.base(&key) > durable_floor.base(&key),
        "the live horizon moved past the save's base"
    );

    let sweep_floor = ArchiveSweepFloorV1::lowest([&durable_floor, &live_floor]);
    assert_eq!(sweep_floor.base(&key), durable_floor.base(&key));
    floor.merge(&sweep_floor);
    let live_keep = run.manifest(&store);
    assert!(delete_unkept(&store, &union(&[&durable_keep, &live_keep])) > 0);

    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(durable, &durable_hash, &plugins)
            .expect("the durable save restores");
    check_production_archive_restore(&restored, &store, &floor).expect("the newest save loads");
    validate_production_archive(&store, &state(&restored)).expect("the newest save audits");
    validate_production_archive(&store, &state(&run)).expect("the live run audits");

    let mut live_only = floor.clone();
    live_only.merge(&live_floor);
    assert_eq!(
        check_production_archive_restore(&restored, &store, &live_only)
            .expect_err("the live floor alone refuses the newest save")
            .code,
        ErrorCode::ArchiveBehindHorizon
    );

    let older = CompactedCanwu::from_continuation_checkpoint_verified(old, &old_hash, &plugins)
        .expect("the older save decodes");
    let error = check_production_archive_restore(&older, &store, &floor)
        .expect_err("a save older than the durable save's base");
    assert_eq!(error.code, ErrorCode::ArchiveBehindHorizon, "{error:?}");
}

/// Review C7. A sweep while a first horizon commit is queued keeps every
/// object a sweep without it keeps, whatever the order of directory ids:
/// the run has no applied horizon, so every index stays marked. Once the
/// commit applies, the window's older indexes leave.
#[test]
fn a_queued_first_horizon_commit_drops_no_index() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(80, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    let without = run.manifest(&store);
    let now = run.time();
    let prepared = state(&run)
        .prepare_production_archive_horizon(PER_COMMIT, &store, now)
        .expect("a horizon batch");
    let receipt = enqueue_production_archive(&mut run, &prepared, &store).expect("queued");
    let mut handle = prepared.retention.clone();
    handle.phase = ProductionArchiveRetentionPhaseV1::DurableIngress;
    let with = run.keep(&store, &[handle.sweep_handle()]);
    for (namespace, ids) in &without {
        let kept = with.get(namespace).cloned().unwrap_or_default();
        let lost: Vec<_> = ids.difference(&kept).collect();
        assert!(
            lost.is_empty(),
            "a queued first horizon commit unmarks {namespace} objects {lost:?}"
        );
    }
    sweep(&run, &store, &[handle.sweep_handle()]);
    validate_production_archive(&store, &state(&run)).expect("the archive audits");

    run.minutes(1);
    finalize_production_archive_retention(&mut run, &store, &receipt).expect("finalized");
    run.minutes(1);
    assert_eq!(state(&run).archive.horizon, prepared.directory.horizon);
    let before = lookup_pages(&store).len();
    sweep(&run, &store, &[]);
    assert!(
        lookup_pages(&store).len() < before,
        "the window's older indexes leave once the horizon applied"
    );
    validate_production_archive(&store, &state(&run)).expect("the archive audits");
}

/// A6. No production test pins 0.30.0 root or directory bytes, so this
/// checks the encodings directly: a root without the opt-in, its archive
/// head, its limits, and every directory it stores carry none of the
/// G-138 keys, so they encode as 0.30.0 encoded them. It stamps nothing,
/// refuses a horizon, has an empty sweep floor, and loads against it.
#[test]
fn without_the_opt_in_nothing_changes() {
    let store = TestArchive::default();
    let mut run = compact(settled_state(40), &store);
    for _ in 0..3 {
        archive(&mut run, &store, PER_COMMIT);
    }
    let head = state(&run);
    let encoded = serde_json::to_value(&head).expect("the root encodes");
    for key in ["horizon", "commit_stamps"] {
        assert!(
            encoded["archive"].get(key).is_none(),
            "the archive head encodes {key}"
        );
    }
    assert!(encoded["limits"].get("archive_horizon_min_age").is_none());
    for id in store.ids(PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE) {
        let bytes = store
            .load_production_archive_object(PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE, &id)
            .expect("a load")
            .expect("the directory");
        let directory: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
        assert!(
            directory.get("horizon").is_none(),
            "directory {id} encodes a horizon"
        );
    }
    let now = run.time();
    assert_refused(
        head.prepare_production_archive_horizon(PER_COMMIT, &store, now),
        "archive_horizon_unset",
    );
    let floor = production_archive_sweep_floor(&run).expect("a floor");
    assert_eq!(floor, ArchiveSweepFloorV1::default());
    check_production_archive_restore(&run, &store, &floor).expect("the run loads");
    let never = execution_key(
        &ProductionExecutionId::new("production:execution:never-archived").expect("ID"),
    );
    assert_eq!(lookup(&run, &store, &never), ArchivedRecordV1::Absent);
}

/// A7. A horizon is refused before it is prepared while the archive is
/// empty, while a handle is open, and while it would not move; a horizon
/// whose age is not due when its boundary settles it is stale. (The
/// boundary's own handle check cannot be reached through public paths:
/// every event that adds a handle also moves the source root, so such a
/// horizon is stale by its source root first.)
#[test]
fn a_horizon_is_refused_while_a_handle_is_open() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(60, AGE_MINUTES), &store);
    let now = run.time();
    assert_refused(
        state(&run).prepare_production_archive_horizon(PER_COMMIT, &store, now),
        "archive_horizon_empty",
    );
    for _ in 0..3 {
        archive(&mut run, &store, PER_COMMIT);
    }
    let now = run.time();
    assert_refused(
        state(&run).prepare_production_archive_horizon(PER_COMMIT, &store, now),
        "archive_horizon_unmoved",
    );
    run.minutes(AGE_MINUTES);
    let open = state(&run)
        .prepare_production_archive(PER_COMMIT, &store)
        .expect("a batch");
    let receipt = enqueue_production_archive(&mut run, &open, &store).expect("queued");
    run.minutes(1);
    let now = run.time();
    assert_refused(
        state(&run).prepare_production_archive_horizon(PER_COMMIT, &store, now),
        "archive_horizon_blocked",
    );
    finalize_production_archive_retention(&mut run, &store, &receipt).expect("finalized");
    run.minutes(1);

    // Prepared for a time the boundary has not reached: not yet due.
    let early = run
        .time()
        .checked_add(SimDuration::minutes(5))
        .expect("a time");
    let premature = state(&run)
        .prepare_production_archive_horizon(PER_COMMIT, &store, early)
        .expect("a horizon batch for a later time");
    let receipt = enqueue_production_archive(&mut run, &premature, &store).expect("queued");
    run.minutes(1);
    let head = state(&run);
    assert_eq!(head.archive.horizon, None);
    assert_eq!(
        head.archive.pending_handles[&receipt.retention_handle_id].phase,
        ProductionArchiveRetentionPhaseV1::RejectedStale
    );
    finalize_production_archive_retention(&mut run, &store, &receipt).expect("finalized");
    run.minutes(1);
    horizon(&mut run, &store, PER_COMMIT);
}

/// A8. A root activated with an archive head of unstamped commits (a
/// migrated campaign) is not old on its first day: its first horizon cannot
/// move until a stamped commit is older than the horizon time, and then the
/// unstamped commits leave behind that stamped base.
#[test]
fn a_migrated_head_leaves_only_behind_a_stamped_base() {
    let plugin = ProductionPlugin;
    let store = TestArchive::default();
    let mut before = runtime(&plugin, settled_state(60), &store);
    let first = archive(&mut before, &store, PER_COMMIT);
    archive(&mut before, &store, PER_COMMIT);
    archive(&mut before, &store, PER_COMMIT);
    let mut migrated = production_state(&before);
    assert!(migrated.archive.commit_stamps.is_empty());
    migrated.limits.archive_horizon_min_age = Some(SimDuration::minutes(AGE_MINUTES));
    let mut run = compact(migrated, &store);
    run.minutes(10 * AGE_MINUTES);
    let now = run.time();
    assert_refused(
        state(&run).prepare_production_archive_horizon(PER_COMMIT, &store, now),
        "archive_horizon_unmoved",
    );
    archive(&mut run, &store, PER_COMMIT);
    let stamped = state(&run).archive.committed_batch_count;
    assert_eq!(
        state(&run)
            .archive
            .commit_stamps
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![stamped]
    );
    run.minutes(AGE_MINUTES);
    let moved = horizon(&mut run, &store, PER_COMMIT);
    assert_eq!(
        moved
            .directory
            .horizon
            .as_ref()
            .expect("a horizon")
            .base_revision,
        stamped
    );
    sweep(&run, &store, &[]);
    assert!(matches!(
        lookup(&run, &store, &execution_key(&first.selected[0])),
        ArchivedRecordV1::BehindHorizon(_)
    ));
}

/// A8 (dating). The state refuses a dating it could not have stamped:
/// stamps or a horizon without the limit, a stamp past the head, stamps out
/// of time order, and a horizon whose base is not its first stamp.
#[test]
fn an_inconsistent_horizon_dating_is_refused() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(60, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
    let sound = state(&run);
    sound.validate().expect("the stamped root validates");

    let mut unset = sound.clone();
    unset.limits.archive_horizon_min_age = None;
    unset.validate().expect_err("stamps without the limit");

    let mut past_head = sound.clone();
    let newest = past_head
        .archive
        .commit_stamps
        .last_key_value()
        .map(|(_, stamp)| stamp.clone())
        .expect("a stamp");
    past_head
        .archive
        .commit_stamps
        .insert(past_head.archive.committed_batch_count + 1, newest);
    past_head.validate().expect_err("a stamp past the head");

    let mut reordered = sound.clone();
    assert!(reordered.archive.commit_stamps.len() > 1);
    let earliest = reordered
        .archive
        .commit_stamps
        .values()
        .next()
        .map(|stamp| stamp.at)
        .expect("a stamp");
    let newest = *reordered
        .archive
        .commit_stamps
        .keys()
        .last()
        .expect("a stamp");
    reordered
        .archive
        .commit_stamps
        .get_mut(&newest)
        .expect("the newest stamp")
        .at = SimTime::from_minutes(earliest.as_minutes() - 1);
    reordered.validate().expect_err("stamps out of time order");

    let mut rebased = sound;
    if let Some(horizon) = &mut rebased.archive.horizon {
        horizon.base_revision += 1;
    }
    rebased
        .validate()
        .expect_err("a horizon whose base is not its first stamp");
}

/// F8. A sparse archive whose every commit is older than the horizon time
/// keeps its newest commit as the base: the base is the previous head,
/// never the horizon commit itself.
#[test]
fn the_horizon_base_is_never_the_horizon_commit() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(60, AGE_MINUTES), &store);
    for _ in 0..3 {
        archive(&mut run, &store, PER_COMMIT);
    }
    let previous = state(&run);
    run.minutes(20 * AGE_MINUTES);
    let moved = horizon(&mut run, &store, PER_COMMIT);
    let applied = moved.directory.horizon.expect("a horizon");
    assert_eq!(
        applied.base_revision,
        previous.archive.committed_batch_count
    );
    assert_eq!(
        Some(&applied.base_root),
        previous.archive.directory_root.as_ref()
    );
    assert!(sweep(&run, &store, &[]) > 0);
    validate_production_archive(&store, &state(&run)).expect("a two-commit window audits");
}

/// A batch prepared from the same root as a horizon commit and queued after
/// it settles stale. Until the host acknowledges it, the manifest keeps its
/// directory, and the restore audit of its open handle passes after a sweep
/// (walks from it stop at the root's base, like every walk); once it is
/// acknowledged, the next sweep drops it and the next horizon is not
/// blocked.
#[test]
fn a_batch_settled_stale_beside_a_horizon_is_kept_until_acknowledged() {
    let store = TestArchive::default();
    let mut run = compact(opted_in(80, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut run, &store, PER_COMMIT);
    }
    run.minutes(AGE_MINUTES);
    let now = run.time();
    let hot = state(&run);
    let moved = hot
        .prepare_production_archive_horizon(PER_COMMIT, &store, now)
        .expect("a horizon batch");
    let beside = hot.prepare_production_archive(5, &store).expect("a batch");
    let moved_receipt = enqueue_production_archive(&mut run, &moved, &store).expect("queued");
    let beside_receipt = enqueue_production_archive(&mut run, &beside, &store).expect("queued");
    run.minutes(1);
    let head = state(&run);
    assert_eq!(head.archive.horizon, moved.directory.horizon);
    assert_eq!(
        head.archive.pending_handles[&beside_receipt.retention_handle_id].phase,
        ProductionArchiveRetentionPhaseV1::RejectedStale
    );
    finalize_production_archive_retention(&mut run, &store, &moved_receipt).expect("finalized");
    run.minutes(1);

    sweep(&run, &store, &[]);
    assert!(
        store
            .ids(PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
            .contains(&beside.directory.id),
        "the stale batch's directory is kept while its handle is open"
    );
    validate_production_archive(&store, &state(&run)).expect("the archive audits");

    finalize_production_archive_retention(&mut run, &store, &beside_receipt).expect("late ack");
    run.minutes(1);
    assert!(sweep(&run, &store, &[]) > 0);
    assert!(
        !store
            .ids(PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE)
            .contains(&beside.directory.id),
        "the stale batch leaves once its handle is acknowledged"
    );
    validate_production_archive(&store, &state(&run)).expect("the archive audits");
    archive(&mut run, &store, PER_COMMIT);
    run.minutes(AGE_MINUTES);
    horizon(&mut run, &store, PER_COMMIT);
}

/// A9. A full run with a horizon commit restores from its snapshot and
/// replays from its journal, both through the checked archive wrappers,
/// to the same snapshot; a compacted fork settles to the same checkpoint.
/// The wrappers' runtime check reads the resource participants of every
/// hot execution, and this production-only run has no resource root, so a
/// last commit archives every execution first, as the archive volume tests
/// do (cross-package review O1).
#[test]
fn exact_replay_of_a_run_with_a_horizon_commit() {
    let plugin = ProductionPlugin;
    let store = TestArchive::default();
    let mut canwu = runtime(&plugin, opted_in(60, AGE_MINUTES), &store);
    for _ in 0..4 {
        archive(&mut canwu, &store, PER_COMMIT);
    }
    canwu.minutes(AGE_MINUTES);
    let mut compacted = canwu.fork().into_compacted().expect("compact interface");
    horizon(&mut canwu, &store, PER_COMMIT);
    archive(&mut canwu, &store, PER_COMMIT);
    archive(&mut canwu, &store, MAX_ARCHIVE_PREPARE_CANDIDATES);
    assert!(
        state(&canwu).executions.is_empty(),
        "every execution is archived before the checked restore"
    );

    let snapshot = canwu.snapshot_json().expect("snapshot");
    let restored = from_production_snapshot_json_with_archives(
        &snapshot,
        &[&plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("restore audits the window and its lookup index");
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot
    );
    let replayed = replay_production_from_journal_with_archives(
        &[&plugin],
        &canwu.replay_journal(),
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("exact replay");
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot
    );

    horizon(&mut compacted, &store, PER_COMMIT);
    archive(&mut compacted, &store, PER_COMMIT);
    archive(&mut compacted, &store, MAX_ARCHIVE_PREPARE_CANDIDATES);
    assert_eq!(compacted.checkpoint_hash(), canwu.checkpoint_hash());
}

/// F6. A horizon commit over a window of more than 40,000 records succeeds:
/// its rebuilt index has more lookup pages than one batch's object budget,
/// and they are written in chunks. The window is one execution and then
/// 40,001 receipt-only commits, one per minute; the horizon's base is the
/// second commit.
#[test]
#[ignore = "release-only horizon over a 40,002-record window"]
fn a_horizon_over_a_40000_record_window_succeeds() {
    const WINDOW_COMMITS: u64 = 40_001;
    const AGE: i64 = 50_000;
    let store = TestArchive::default();
    let mut run = compact(opted_in(1, AGE), &store);
    let first = archive(&mut run, &store, PER_COMMIT);
    // Past the stamp interval (AGE / 64 minutes), so the second commit is
    // stamped and can be the base.
    run.minutes(AGE / 64 + 1);
    let mut receipt = None;
    for _ in 0..=WINDOW_COMMITS {
        if let Some(previous) = receipt.take() {
            finalize_production_archive_retention(&mut run, &store, &previous).expect("finalized");
        }
        let prepared = state(&run)
            .prepare_production_archive(1, &store)
            .expect("a receipt-only batch");
        receipt = Some(enqueue_production_archive(&mut run, &prepared, &store).expect("queued"));
        run.minutes(1);
    }
    let last = receipt.take().expect("a receipt");
    finalize_production_archive_retention(&mut run, &store, &last).expect("finalized");
    run.minutes(1);
    let head = state(&run);
    let second_stamp = head.archive.commit_stamps[&2].at;
    let remaining = second_stamp.as_minutes() + 1 + AGE - run.time().as_minutes();
    assert!(remaining > 0);
    run.minutes(remaining);

    let now = run.time();
    let prepared = state(&run)
        .prepare_production_archive_horizon(1, &store, now)
        .expect("a horizon over the whole window");
    let applied = prepared.directory.horizon.clone().expect("a horizon");
    assert_eq!(applied.base_revision, 2);
    assert!(
        prepared.lookup_pages.len() > MAX_ARCHIVE_OBJECTS_PER_BATCH,
        "the rebuilt index exceeds one batch's object budget ({} pages)",
        prepared.lookup_pages.len()
    );
    commit(&mut run, &store, &prepared);
    let head = state(&run);
    assert_eq!(head.archive.horizon, Some(applied));
    assert!(head.archive.committed_batch_count - 2 + 1 > 40_000);
    sweep(&run, &store, &[]);
    validate_production_archive(&store, &head).expect("the window audits");
    assert!(matches!(
        lookup(&run, &store, &execution_key(&first.selected[0])),
        ArchivedRecordV1::BehindHorizon(_)
    ));
    let window_receipt = ProductionTerminalArchiveKeyV1::ArchiveMaintenanceReceipt(
        ProductionArchiveReceiptId::new("canwu.production:archive-receipt:2").expect("receipt ID"),
    );
    assert!(matches!(
        lookup(&run, &store, &window_receipt),
        ArchivedRecordV1::Found(ProductionArchivedRecordV1::ArchiveMaintenanceReceipt(_))
    ));
}
