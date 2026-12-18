//! G-141: the production restore validators take any `CanwuRun` handle.
//!
//! A host that restores a save into a `CompactedCanwu` checks its production
//! roots with `validate_production_runtime` and
//! `validate_production_runtime_with_archives` as a host of a full run does.
//! One save, checked on the live `Canwu` that wrote it and on the
//! `CompactedCanwu` restored from its continuation checkpoint, gets the same
//! answer from the same stores; a store that lost an archived record behind
//! the archive head is refused alike on both.
//!
//! The run is production-only, from the shared fixture: settled executions
//! that two ordinary archive commits take out of the hot root, so the check
//! walks the archive chain from its head back to the first commit. No test
//! here has been run by its author (the package rules forbid it).

mod support;

use canwu_api::{
    Canwu, CanwuError, CanwuRun, CompactedCanwu, ErrorCode, SimDuration, SimulationPlugin,
};
use canwu_production::*;
use support::*;

/// Settled executions in the root: more than one commit takes.
const EXECUTIONS: usize = 16;

/// Records one ordinary commit takes: executions, plus the receipt of the
/// commit before it from the second commit on.
const PER_COMMIT: usize = 9;

/// More commits than [`EXECUTIONS`] can need, so a fixture that stops
/// archiving fails instead of looping.
const MAX_COMMITS: usize = 4;

fn state<R: CanwuRun + ?Sized>(run: &R) -> ProductionState {
    production_root_state(run, None)
        .expect("production state")
        .expect("a production root")
}

fn minutes(run: &mut Canwu, minutes: i64) {
    run.advance_canonical(SimDuration::minutes(minutes))
        .expect("boundaries");
}

/// Prepares, queues, settles, and acknowledges one ordinary commit of
/// [`PER_COMMIT`] records: two minutes.
fn commit(run: &mut Canwu, store: &TestArchive) -> PreparedProductionArchiveBatchV1 {
    let prepared = state(run)
        .prepare_production_archive(PER_COMMIT, store)
        .expect("an archive batch");
    let receipt = enqueue_production_archive(run, &prepared, store).expect("the commit is queued");
    minutes(run, 1);
    finalize_production_archive_retention(run, store, &receipt).expect("finalized");
    minutes(run, 1);
    prepared
}

/// A live run whose settled executions are all archived, and the first
/// commit, which the later ones leave behind the archive head.
fn archived_run(store: &TestArchive) -> (Canwu, PreparedProductionArchiveBatchV1) {
    let mut run = runtime(&ProductionPlugin, settled_state(EXECUTIONS), store);
    let first = commit(&mut run, store);
    assert!(
        first.selected.len() > 1 && first.directory.previous_root.is_none(),
        "the first commit archives executions"
    );
    let mut commits = 1;
    while !state(&run).executions.is_empty() {
        assert!(commits < MAX_COMMITS, "every execution archives");
        commit(&mut run, store);
        commits += 1;
    }
    let head = state(&run);
    assert!(commits > 1, "the first commit is behind the archive head");
    assert!(head.archive.pending_handles.is_empty());
    assert_eq!(
        head.archive.archived_execution_count,
        u64::try_from(EXECUTIONS).expect("count")
    );
    assert_ne!(
        head.archive.directory_root.as_ref(),
        Some(&first.directory.id),
        "the head is a later commit"
    );
    // The first commit's executions are read through the head's lookup
    // index.
    for execution in &first.selected {
        assert!(
            archived_production_terminal_record(
                &head,
                store,
                &ProductionTerminalArchiveKeyV1::Execution(execution.clone()),
            )
            .expect("an archive lookup")
            .as_found()
            .is_some(),
            "an execution behind the head is archived"
        );
    }
    (run, first)
}

/// Saves `run` as a continuation checkpoint and restores it compacted.
fn restore_compacted(run: &Canwu) -> CompactedCanwu {
    let plugin = ProductionPlugin;
    let plugins: [&dyn SimulationPlugin; 1] = [&plugin];
    let (checkpoint, hash) = run.continuation_checkpoint().expect("a save");
    let restored =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
            .expect("the save restores");
    assert_eq!(restored.checkpoint_hash(), run.checkpoint_hash());
    assert_eq!(state(&restored), state(run));
    restored
}

fn assert_same_error(live: &CanwuError, compacted: &CanwuError) {
    assert_eq!(live.code, compacted.code, "{live:?} / {compacted:?}");
    assert_eq!(live.message, compacted.message);
}

/// One save with archived executions validates against both stores on the
/// live run and on its compacted restore, through a `dyn CanwuRun` too.
/// Without the archive providers the same save is refused alike on both.
#[test]
fn an_archived_save_validates_alike_on_the_live_and_the_compacted_handle() {
    let store = TestArchive::default();
    let (live, _) = archived_run(&store);
    let compacted = restore_compacted(&live);

    validate_production_runtime_with_archives(&live, &store, &store)
        .expect("the live run validates against its archives");
    validate_production_runtime_with_archives(&compacted, &store, &store)
        .expect("the compacted restore validates against the same archives");
    let as_dyn: &dyn CanwuRun = &compacted;
    validate_production_runtime_with_archives(as_dyn, &store, &store)
        .expect("a dyn CanwuRun handle validates");

    let live_error =
        validate_production_runtime(&live).expect_err("an archived root needs its provider");
    let compacted_error = validate_production_runtime(&compacted)
        .expect_err("an archived root needs its provider on the compacted restore too");
    assert_eq!(live_error.code, ErrorCode::InvalidDomainRecord);
    assert_same_error(&live_error, &compacted_error);
}

/// A save whose root holds no archive and no execution validates without
/// providers on the live run and on its compacted restore.
#[test]
fn an_unarchived_save_validates_alike_without_providers() {
    let store = TestArchive::default();
    let mut live = runtime(&ProductionPlugin, settled_state(0), &store);
    minutes(&mut live, 2);
    let compacted = restore_compacted(&live);

    validate_production_runtime(&live).expect("the live run validates");
    validate_production_runtime(&compacted).expect("the compacted restore validates");
    validate_production_runtime_with_archives(&live, &store, &store)
        .expect("the live run validates with providers");
    validate_production_runtime_with_archives(&compacted, &store, &store)
        .expect("the compacted restore validates with providers");
}

/// The blob of the first commit, which holds executions behind the archive
/// head, is deleted from the store after the save. Both handles walk the
/// chain from the head, reach the first commit's directory, and refuse the
/// save with the same error.
#[test]
fn a_missing_archived_record_is_refused_alike_on_both_handles() {
    let store = TestArchive::default();
    let (live, first) = archived_run(&store);
    let compacted = restore_compacted(&live);
    validate_production_runtime_with_archives(&live, &store, &store)
        .expect("the store is whole before the deletion");

    let blob = first.directory.blob_ids[0].clone();
    store
        .remove(PRODUCTION_ARCHIVE_BLOB_NAMESPACE, &blob)
        .expect("the first commit's blob was stored");

    let live_error = validate_production_runtime_with_archives(&live, &store, &store)
        .expect_err("the live run is refused");
    let compacted_error = validate_production_runtime_with_archives(&compacted, &store, &store)
        .expect_err("the compacted restore is refused");
    assert_eq!(live_error.code, ErrorCode::InvalidDomainRecord);
    assert!(
        live_error
            .message
            .contains("production archive blob referenced by the directory is missing"),
        "{live_error:?}"
    );
    assert_same_error(&live_error, &compacted_error);
}
