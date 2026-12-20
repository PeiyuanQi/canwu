//! Unit tests of the resource archive horizon (G-140, §11: tests 11 and 23).
//!
//! They call the boundary's horizon checks (`check_horizon_commit`, the
//! `apply` side of a horizon step) with verified commits that the canonical
//! enqueue check would never let through, on states made by real runs. The
//! runs come from the shared G-140 fixture, included here so that its types
//! are this crate's own.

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

use crate::horizon_step::{HorizonEffect, check_horizon_commit};
use crate::{
    PreparedResourceArchiveBatchV1, RESOURCE_ARCHIVE_PIN_ARCHIVE,
    ResourceArchiveHorizonRefusalV1 as Refusal, ResourceArchiveMaintenanceDispositionV1,
    ResourceArchiveStepBudgetV1, ResourceState, VerifiedResourceArchiveCommitV1,
    enqueue_resource_archive, finalize_resource_archive_retention,
};
use canwu_api::{ArchivePinHolder, ArchivePinSet, CompactedCanwu, SimDuration, SimTime};
use fixture::{
    Fx, HOLDER_PLUGIN_NAME, Host, Store, compact_run, days, limits, outcome_key, pin_of, world,
};
use std::collections::{BTreeMap, BTreeSet};

/// `H`, in days.
const H_DAYS: i64 = 180;

fn opted(seed: u64) -> Fx<CompactedCanwu> {
    let store = Store::default();
    Fx::new(
        compact_run(seed, world(limits(Some(SimDuration::days(H_DAYS)))), &store),
        store,
    )
}

fn filler_name(at: SimTime) -> String {
    format!("filler:{}", at.as_minutes())
}

/// One filler operation and the commits that archive it, at `at`.
fn filler(fx: &mut Fx<CompactedCanwu>, at: SimTime) {
    fx.settle_at(at);
    fx.allocate(&filler_name(at));
    fx.commit_all();
}

/// `names` archived at day 1; the first, no-move advance drawn at day
/// H + 10; at day H + 40 an applied commit and a stale one prepared from the
/// same root, then a filler, all archived (so the stale receipt is in the
/// window, not hot); and the clock at day 2H + 20, where the next advance
/// draws its line at the applied commit of day H + 40 and cuts at the first
/// line. Returns the stale receipt's sequence.
fn at_the_cutting_advance(fx: &mut Fx<CompactedCanwu>, names: &[&str]) -> u64 {
    fx.settle_at(days(1));
    for name in names {
        fx.allocate(name);
    }
    // The first commit is explicit: `commit_all` leaves a lone candidate,
    // which it takes for the last commit's receipt.
    fx.commit();
    fx.commit_all();
    filler(fx, days(H_DAYS + 10));
    assert!(!fx.advance(None).is_empty(), "the first line is drawn");
    fx.prune_all();

    fx.settle_at(days(H_DAYS + 40));
    for index in 0..3 {
        fx.allocate(&format!("stale:{index}"));
    }
    let hot = fx.state();
    let count = hot.terminal_archive_candidates.len();
    let first = hot
        .prepare_resource_archive(count, &fx.store)
        .expect("first");
    let second = hot
        .prepare_resource_archive(count - 1, &fx.store)
        .expect("second");
    let first = enqueue_resource_archive(&mut fx.run, &first, &fx.store).expect("first");
    let second = enqueue_resource_archive(&mut fx.run, &second, &fx.store).expect("second");
    fx.settle();
    let stale = fx.receipt_of(&second.retention_handle_id);
    assert_eq!(
        stale.disposition,
        ResourceArchiveMaintenanceDispositionV1::RejectedStale
    );
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &first).expect("ack");
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &second).expect("ack");
    fx.settle();
    filler(fx, days(H_DAYS + 40));
    assert!(
        !fx.state()
            .archive_maintenance_receipts
            .contains_key(&stale.sequence),
        "the stale receipt is archived"
    );
    fx.settle_at(days(2 * H_DAYS + 20));
    stale.sequence
}

/// The opening step of the next advance, stored and verified in a copy of
/// the run's store, with that copy.
fn verified_step(fx: &Fx<CompactedCanwu>) -> (VerifiedResourceArchiveCommitV1, Store) {
    let prepared: PreparedResourceArchiveBatchV1 =
        fx.prepare_step(true, None).expect("an advance opens");
    let scratch = fx.store.deep_copy();
    let commit = prepared.store_and_verify(&scratch).expect("verified");
    (commit, scratch)
}

/// The boundary's horizon checks of `commit` against `state`, at the run's
/// time, with `pins` as the participants' answer.
fn check(
    state: &ResourceState,
    store: &Store,
    commit: &VerifiedResourceArchiveCommitV1,
    at: SimTime,
    pins: &ArchivePinSet,
) -> Result<HorizonEffect, Refusal> {
    check_horizon_commit(state, store, commit, at, &mut || Ok(pins.clone()))
        .expect("no store error")
}

fn pins_of(keys: &[(String, &str)]) -> ArchivePinSet {
    let mut pins: BTreeMap<String, BTreeSet<ArchivePinHolder>> = BTreeMap::new();
    for (key, label) in keys {
        pins.entry(key.clone())
            .or_default()
            .insert(ArchivePinHolder {
                plugin: HOLDER_PLUGIN_NAME.to_owned(),
                holder: (*label).to_owned(),
            });
    }
    ArchivePinSet {
        archive: RESOURCE_ARCHIVE_PIN_ARCHIVE.to_owned(),
        pins,
    }
}

fn no_pins() -> ArchivePinSet {
    pins_of(&[])
}

/// Test 11 (S3.7, r2 A7). Proves the handle rule of the apply side: a
/// horizon commit that passes against a quiet root is refused with
/// `HandleOpen` against the same run once an ordinary commit applied and
/// its retention handle is not yet acknowledged, and against a root that
/// holds a `RejectedStale` receipt hot; once the handle is acknowledged the
/// refusal is no longer `HandleOpen`. A build that checks only the commit's
/// own handle, or ignores stale receipts, applies a horizon step while
/// another commit's objects may still be swept, so it fails.
#[test]
fn a_horizon_is_refused_while_a_handle_is_open() {
    let mut fx = opted(2311);
    at_the_cutting_advance(&mut fx, &["u11:x"]);
    let (commit, scratch) = verified_step(&fx);
    let at = fx.now();
    check(&fx.state(), &scratch, &commit, at, &no_pins()).expect("a quiet root passes");

    // An ordinary commit applied, its handle not acknowledged.
    fx.allocate("u11:other");
    let hot = fx.state();
    let ordinary = hot
        .prepare_resource_archive(hot.terminal_archive_candidates.len(), &fx.store)
        .expect("prepare");
    let ingress = enqueue_resource_archive(&mut fx.run, &ordinary, &fx.store).expect("enqueue");
    fx.settle();
    let open = fx.state();
    assert!(
        !open.archive_retention_handles.is_empty(),
        "a handle is open"
    );
    assert_eq!(
        check(&open, &fx.store, &commit, at, &no_pins()).err(),
        Some(Refusal::HandleOpen)
    );

    // Acknowledged: no longer the handle rule.
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &ingress).expect("ack");
    fx.settle();
    let quiet = fx.state();
    assert!(quiet.archive_retention_handles.is_empty());
    assert_ne!(
        check(&quiet, &fx.store, &commit, at, &no_pins()).err(),
        Some(Refusal::HandleOpen)
    );

    // A stale receipt held hot.
    let mut stale = quiet;
    let (sequence, receipt) = stale
        .archive_maintenance_receipts
        .iter()
        .next_back()
        .map(|(sequence, receipt)| (*sequence, receipt.clone()))
        .expect("a hot receipt");
    let mut forged = receipt;
    forged.sequence = sequence + 1;
    forged.disposition = ResourceArchiveMaintenanceDispositionV1::RejectedStale;
    stale
        .archive_maintenance_receipts
        .insert(sequence + 1, forged);
    assert_eq!(
        check(&stale, &fx.store, &commit, at, &no_pins()).err(),
        Some(Refusal::HandleOpen)
    );
}

/// Test 23 (S13, N5), the opening commit's forgeries. Starting from a
/// verified opening step that passes, each forged copy is refused with its
/// own refusal: a carried key that is not behind the cut
/// (`CarriedNotBehindCut`); the line's receipt replaced by a `RejectedStale`
/// receipt standing beside the line's commit, or a line above revision 1
/// with no previous receipt (`LineMisplaced`); a cut that names no receipt,
/// a cut at the new line, or a no-move cut naming a receipt
/// (`CutMisplaced`); and a step that works with no advance open and none
/// opened (`AdvanceMisplaced`). A build whose apply side trusts the
/// prepared commit applies each of them.
#[test]
fn forged_horizon_commits_are_refused_in_apply() {
    let mut fx = opted(2323);
    let stale_sequence = at_the_cutting_advance(&mut fx, &["u23:x"]);
    let state = fx.state();
    let at = fx.now();
    let (commit, store) = verified_step(&fx);
    let refusal = |forged: &VerifiedResourceArchiveCommitV1| {
        check(&state, &store, forged, at, &no_pins()).err()
    };
    assert_eq!(refusal(&commit), None, "the canonical commit passes");
    let open = commit
        .horizon
        .as_ref()
        .and_then(|horizon| horizon.open.clone())
        .expect("an opening step");
    assert!(open.line_revision > 1);
    assert!(open.cut_revision > 1, "this advance moves the cut");
    let with_open = |change: &dyn Fn(&mut crate::ResourceArchiveHorizonOpenV1)| {
        let mut forged = commit.clone();
        let step = forged.horizon.as_mut().expect("a horizon step");
        change(step.open.as_mut().expect("an opening step"));
        forged
    };

    // CarriedNotBehindCut: a window key after the target cut.
    let window = outcome_key(&filler_name(days(H_DAYS + 40)));
    let mut forged = commit.clone();
    forged.carried.push(window.clone());
    assert_eq!(
        refusal(&forged),
        Some(Refusal::CarriedNotBehindCut { key: window })
    );

    // LineMisplaced: a RejectedStale receipt at the line, and a line above
    // revision 1 that names no previous receipt.
    assert_eq!(
        refusal(&with_open(
            &|open| open.line_receipt_sequence = stale_sequence
        )),
        Some(Refusal::LineMisplaced)
    );
    assert_eq!(
        refusal(&with_open(
            &|open| open.line_previous_receipt_sequence = None
        )),
        Some(Refusal::LineMisplaced)
    );

    // CutMisplaced.
    assert_eq!(
        refusal(&with_open(&|open| open.cut_receipt_sequence = None)),
        Some(Refusal::CutMisplaced)
    );
    let line = open.line_revision;
    let line_sequence = open.line_receipt_sequence;
    assert_eq!(
        refusal(&with_open(&|open| {
            open.cut_revision = line;
            open.cut_receipt_sequence = Some(line_sequence);
        })),
        Some(Refusal::CutMisplaced)
    );
    let cut_sequence = open.cut_receipt_sequence;
    assert_eq!(
        refusal(&with_open(&|open| {
            open.cut_revision = 1;
            open.cut_receipt_sequence = cut_sequence;
        })),
        Some(Refusal::CutMisplaced)
    );

    // AdvanceMisplaced: continuing while none is open.
    let mut forged = commit.clone();
    forged.horizon.as_mut().expect("a horizon step").open = None;
    assert_eq!(refusal(&forged), Some(Refusal::AdvanceMisplaced));
}

/// Test 23, `AdvanceMisplaced` for opening while an advance is open. The
/// run carries three pinned records one a step, so its first step opens the
/// advance without closing it; that same opening commit, checked against
/// the root after it applied, is refused. A build that lets a second open
/// replace the first restarts the carry and the build mid-way, so it fails.
#[test]
fn forged_horizon_commits_are_refused_in_apply_opening_while_open() {
    let mut fx = opted(2324);
    let names = ["u23:a", "u23:b", "u23:c"];
    at_the_cutting_advance(&mut fx, &names);
    fx.set_pins(
        &names
            .iter()
            .map(|name| (pin_of(&outcome_key(name)), "project".to_owned()))
            .collect::<Vec<_>>(),
    );
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    let at = fx.now();
    let (commit, _) = verified_step(&fx);
    let prepared = fx.prepare_step(true, None).expect("an advance opens");
    let step = fx.apply_step(prepared);
    assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
    assert!(!step.closes(), "one record a step does not close");
    let opened = fx.state();
    assert!(
        opened
            .archive_horizon
            .as_ref()
            .is_some_and(|horizon| horizon.advance.is_some())
    );
    assert_eq!(
        check(&opened, &fx.store, &commit, at, &fx.run.pins()).err(),
        Some(Refusal::AdvanceMisplaced)
    );
}

/// Test 23, a line at revision 1. Proves that a line drawn at the first
/// archive commit needs no receipt of revision 0: with one commit, older
/// than `now − H`, the opening step's line is revision 1 with no previous
/// receipt and passes; the same step naming a previous receipt is
/// `LineMisplaced`. A build that demands a previous receipt for every line
/// can never draw this line, so it fails.
#[test]
fn forged_horizon_commits_are_refused_in_apply_line_at_revision_one() {
    let mut fx = opted(2325);
    fx.settle_at(days(1));
    fx.allocate("u23:one");
    fx.commit();
    assert_eq!(fx.state().archive_head.revision, 1);
    let first_receipt = *fx
        .state()
        .archive_maintenance_receipts
        .keys()
        .next()
        .expect("the commit's receipt");
    fx.settle_at(days(1 + H_DAYS + 10));
    let state = fx.state();
    let at = fx.now();
    let (commit, store) = verified_step(&fx);
    let open = commit
        .horizon
        .as_ref()
        .and_then(|horizon| horizon.open.clone())
        .expect("an opening step");
    assert_eq!(open.line_revision, 1);
    assert_eq!(open.line_previous_receipt_sequence, None);
    check(&state, &store, &commit, at, &no_pins()).expect("a line at revision 1 passes");
    let mut forged = commit.clone();
    forged
        .horizon
        .as_mut()
        .and_then(|horizon| horizon.open.as_mut())
        .expect("an opening step")
        .line_previous_receipt_sequence = Some(first_receipt);
    assert_eq!(
        check(&state, &store, &forged, at, &no_pins()).err(),
        Some(Refusal::LineMisplaced)
    );
}

/// Test 23, B7. Proves the closing commit's pin check against the
/// pre-commit index: a step prepared with no pin, checked with a pin on a
/// record behind the target cut that it does not carry, is refused with
/// `PinNotCarried` naming the key and holder (not counted as dangling);
/// the step prepared with that pin carries it and passes with nothing
/// unresolved; a pin on a key in no index and not hot passes and is listed
/// as unresolved, to be counted as dangling. A build that counts the
/// uncarried pin as dangling closes past a held record, so it fails.
#[test]
fn forged_horizon_commits_are_refused_in_apply_pin_checks() {
    let mut fx = opted(2326);
    at_the_cutting_advance(&mut fx, &["u23:x"]);
    let x = pin_of(&outcome_key("u23:x"));
    let nowhere = pin_of(&outcome_key("u23:nowhere"));
    let state = fx.state();
    let at = fx.now();
    let (bare, store) = verified_step(&fx);
    assert!(bare.horizon.as_ref().is_some_and(|horizon| horizon.closes));
    assert!(bare.carried.is_empty());
    assert_eq!(
        check(
            &state,
            &store,
            &bare,
            at,
            &pins_of(&[(x.clone(), "project")])
        )
        .err(),
        Some(Refusal::PinNotCarried {
            key: x.clone(),
            holder: ArchivePinHolder {
                plugin: HOLDER_PLUGIN_NAME.to_owned(),
                holder: "project".to_owned(),
            },
        })
    );
    let dangling = check(
        &state,
        &store,
        &bare,
        at,
        &pins_of(&[(nowhere.clone(), "project")]),
    )
    .expect("a pin in no index passes");
    assert_eq!(dangling.unresolved_pins, Some(vec![nowhere]));

    fx.set_pins(&[(x.clone(), "project".to_owned())]);
    let state = fx.state();
    let at = fx.now();
    let (carrying, store) = verified_step(&fx);
    assert!(carrying.carried.contains(&outcome_key("u23:x")));
    let passed = check(&state, &store, &carrying, at, &pins_of(&[(x, "project")]))
        .expect("the carried pin passes");
    assert_eq!(passed.unresolved_pins, Some(Vec::new()));
}

/// Test 23 (r1b R5), the build's and the prune's forgeries, and the steps
/// that work with nothing open. From verified canonical steps that pass,
/// each forged copy is refused with its own refusal:
/// - the opening step's build not starting at the cursor, ending at or
///   before its start, or ending past the target (`BuildMisplaced`); a
///   closing step whose build stops short of the target (`BuildIncomplete`);
/// - a build, or a carry, with no advance open and none opened, and a
///   commit with no advance and no pass open (`AdvanceMisplaced`,
///   `PruneMisplaced`);
/// - a prune step whose walk is missing, starts off the pass's cursor, or
///   ends before keys it prunes (`PruneMisplaced`); one pruning more than
///   16,384 keys (`PruneExceedsCommit`); one pruning a window key
///   (`PrunedNotStale`);
/// - and (N28) a prepared prune step whose walk skips a stale entry fails
///   the enqueue.
///
/// An apply side that trusts the prepared build or walk (deleting a live
/// window key's index entry, or closing with the build unfinished) applies
/// one of these, so it fails.
#[test]
fn forged_horizon_commits_are_refused_in_apply_build_and_prune() {
    let mut fx = opted(2327);
    at_the_cutting_advance(&mut fx, &["u23:p", "u23:q", "u23:r", "u23:s"]);
    let state = fx.state();
    let at = fx.now();
    let (commit, store) = verified_step(&fx);
    let refusal =
        |state: &ResourceState, store: &Store, forged: &VerifiedResourceArchiveCommitV1| {
            check(state, store, forged, at, &no_pins()).err()
        };
    assert_eq!(refusal(&state, &store, &commit), None, "the opening passes");
    let step = commit.horizon.clone().expect("a horizon step");
    assert!(step.closes, "the opening step closes");
    let build = step.build.clone().expect("the opening step builds");
    let target = step.open.as_ref().expect("an opening step").cut_revision;
    let with_step = |change: &dyn Fn(&mut crate::ResourceArchiveHorizonCommitV1)| {
        let mut forged = commit.clone();
        change(forged.horizon.as_mut().expect("a horizon step"));
        forged
    };
    let with_build = |change: &dyn Fn(&mut crate::ResourceArchiveFilterBuildV1)| {
        with_step(&|step| change(step.build.as_mut().expect("a build")))
    };

    // BuildMisplaced: off the cursor, empty, past the target.
    let mut off = build.from.clone();
    off.ordinal += 1;
    assert_eq!(
        refusal(
            &state,
            &store,
            &with_build(&|build| build.from = off.clone())
        ),
        Some(Refusal::BuildMisplaced)
    );
    assert_eq!(
        refusal(
            &state,
            &store,
            &with_build(&|build| build.to = build.from.clone())
        ),
        Some(Refusal::BuildMisplaced)
    );
    assert_eq!(
        refusal(
            &state,
            &store,
            &with_build(
                &|build| build.to = crate::ResourceArchiveSourcePositionV1::first_of(target + 1)
            )
        ),
        Some(Refusal::BuildMisplaced)
    );
    // BuildIncomplete: a closing step whose build stops one record in.
    let mut short = build.from.clone();
    short.ordinal += 1;
    assert!(short < crate::ResourceArchiveSourcePositionV1::first_of(target));
    assert_eq!(
        refusal(
            &state,
            &store,
            &with_build(&|build| build.to = short.clone())
        ),
        Some(Refusal::BuildIncomplete)
    );

    // AdvanceMisplaced: a build, or a carry, with no advance open and none
    // opened.
    let builds_only = with_step(&|step| {
        step.open = None;
        step.closes = false;
    });
    assert!(builds_only.carried.is_empty());
    assert_eq!(
        refusal(&state, &store, &builds_only),
        Some(Refusal::AdvanceMisplaced)
    );
    let mut carries_only = with_step(&|step| {
        step.open = None;
        step.closes = false;
        step.build = None;
    });
    carries_only.carried.push(outcome_key("u23:p"));
    assert_eq!(
        refusal(&state, &store, &carries_only),
        Some(Refusal::AdvanceMisplaced)
    );
    // PruneMisplaced: no advance and no pass open.
    assert!(
        state
            .archive_horizon
            .as_ref()
            .is_some_and(|horizon| horizon.prune.is_none())
    );
    let idle = with_step(&|step| {
        step.open = None;
        step.closes = false;
        step.build = None;
    });
    assert_eq!(
        refusal(&state, &store, &idle),
        Some(Refusal::PruneMisplaced)
    );

    // The close applies and opens a pass; its first prune step.
    let prepared = fx.prepare_step(true, None).expect("an advance opens");
    let closed = fx.apply_step(prepared);
    assert!(closed.applied() && closed.closes());
    let state = fx.state();
    assert!(
        state
            .archive_horizon
            .as_ref()
            .and_then(|horizon| horizon.prune.as_ref())
            .is_some_and(|pass| pass.cursor.is_none()),
        "the close opens a pass at the start of the key space"
    );
    let at = fx.now();
    let prune = fx.prepare_step(false, None).expect("a prune step");
    let scratch = fx.store.deep_copy();
    let commit = prune.store_and_verify(&scratch).expect("verified");
    let refusal = |forged: &VerifiedResourceArchiveCommitV1| {
        check(&state, &scratch, forged, at, &no_pins()).err()
    };
    assert_eq!(refusal(&commit), None, "the prune step passes");
    let step = commit.horizon.clone().expect("a horizon step");
    assert!(
        step.pruned.len() >= 2,
        "{} stale entries",
        step.pruned.len()
    );
    let with_step = |change: &dyn Fn(&mut crate::ResourceArchiveHorizonCommitV1)| {
        let mut forged = commit.clone();
        change(forged.horizon.as_mut().expect("a horizon step"));
        forged
    };

    // PruneMisplaced: no walk, a walk off the cursor, keys past its end.
    assert_eq!(
        refusal(&with_step(&|step| step.prune_walk = None)),
        Some(Refusal::PruneMisplaced)
    );
    let first = step.pruned[0].clone();
    assert_eq!(
        refusal(&with_step(&|step| {
            step.prune_walk.as_mut().expect("a walk").from = Some(first.clone());
        })),
        Some(Refusal::PruneMisplaced)
    );
    assert_eq!(
        refusal(&with_step(&|step| {
            step.prune_walk.as_mut().expect("a walk").to = Some(first.clone());
        })),
        Some(Refusal::PruneMisplaced)
    );
    // PruneExceedsCommit: 16,385 keys in one step.
    let many: Vec<String> = (0..=crate::MAX_RESOURCE_ARCHIVE_PRUNE_KEYS)
        .map(|index| format!("{index:064x}"))
        .collect();
    assert_eq!(
        refusal(&with_step(&|step| {
            step.prune_walk.as_mut().expect("a walk").to = None;
            step.pruned.clone_from(&many);
        })),
        Some(Refusal::PruneExceedsCommit)
    );
    // PrunedNotStale: a window key's entry.
    let window =
        crate::resource_archive_lookup_key_digest(&outcome_key(&filler_name(days(H_DAYS + 40))))
            .expect("digest");
    assert_eq!(
        refusal(&with_step(&|step| {
            step.prune_walk.as_mut().expect("a walk").to = None;
            step.pruned.push(window.clone());
            step.pruned.sort();
        })),
        Some(Refusal::PrunedNotStale {
            key: window.clone()
        })
    );

    // N28: a prepared walk that skips a stale entry fails the enqueue.
    let mut skipping = prune.clone();
    skipping
        .horizon
        .as_mut()
        .expect("a horizon step")
        .pruned
        .remove(0);
    let error = enqueue_resource_archive(&mut fx.run, &skipping, &fx.store)
        .expect_err("the enqueue recomputes the walk");
    assert_eq!(error.code, canwu_api::ErrorCode::InvalidArchive);
    let step = fx.apply_step(prune);
    assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
}

/// Code review r2, m1 and m2: a step's read charge is exactly the bytes its
/// prepare loads. Every step of a cutting advance over 6,000 leaving
/// records, at the smallest byte budget, charges as read the distinct bytes
/// the prepare loaded from the store in every resource namespace: the
/// opening's line search (directories, membership pages, blobs) and the
/// line's and cut's receipts, which its assembly reads through the lookup
/// index (G-140 run 7), the blobs, the commit directories its build walks,
/// the lookup pages, and the filter pages its build's inserts read, the
/// declined unit among them. No prune pass is open during the advance (the
/// first advance closes without moving the cut). A build charged by a fixed
/// figure a key, one that leaves the directory chain uncharged, or an
/// opening that leaves its receipts' lookup paths uncharged fails here.
#[test]
fn a_build_step_charges_exactly_what_it_reads() {
    let mut fx = opted(1191);
    // 6,000 records archived at day 1, as the gap suite's build-restore
    // test takes them: its build at this budget takes several steps.
    fx.settle_at(days(1));
    let mut records = 0;
    let mut batch = 0;
    while records < 6_000 {
        records += fx
            .allocate_batch(&format!("charged:{batch}"), (6_000 - records).min(200))
            .len();
        fx.commit_all();
        batch += 1;
    }
    at_the_cutting_advance(&mut fx, &[]);
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1_024,
        max_read_bytes: Some(crate::MIN_RESOURCE_ARCHIVE_STEP_BYTES),
        max_write_bytes: Some(crate::MIN_RESOURCE_ARCHIVE_STEP_BYTES),
    };
    let mut open = true;
    let mut builds = 0;
    loop {
        let objects = fx.store.resource_objects();
        let state = fx.state();
        let pins = fx.run.pins();
        fx.store.take_host_loads();
        let (prepared, estimate) = state
            .prepare_resource_archive_horizon_estimated(
                fx.candidate_limit,
                fx.budget,
                open,
                &fx.store,
                fx.now(),
                None,
                &pins,
            )
            .expect("prepare a horizon step")
            .expect("a step is due");
        let loaded: u64 = fx
            .store
            .take_host_loads()
            .keys()
            .filter_map(|(namespace, id)| objects.get(namespace).and_then(|ids| ids.get(id)))
            .map(|bytes| bytes.len() as u64)
            .sum();
        // A prune step's assembly also reads the sibling leaves a delete
        // folds; none is open before this advance closes.
        let prunes = prepared
            .horizon
            .as_ref()
            .is_some_and(|horizon| horizon.prune_walk.is_some());
        assert!(!prunes, "no prune pass is open during the advance");
        assert_eq!(
            estimate.read_bytes, loaded,
            "a step (opening {open}) charged {} bytes of reads for {loaded} loaded \
             ({estimate:?})",
            estimate.read_bytes
        );
        if !open
            && prepared
                .horizon
                .as_ref()
                .is_some_and(|horizon| horizon.build.is_some())
        {
            builds += 1;
        }
        let step = fx.apply_step(prepared);
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
        if step.closes() {
            break;
        }
        open = false;
    }
    assert!(builds >= 1, "{builds} build steps after the opening");
}

/// G-140 hardening H1 (CM Design, 2026-12-18): a step's read-back charge
/// is exactly what its enqueue reads back. An advance that cuts 6,000
/// leaving records and carries 1,500 pinned ones, and the prune pass its
/// close opens, run at the smallest byte budget; for each step, the
/// read-back the prepare charged (`read_back_bytes`) equals the bytes
/// `store_and_verify` loads from a copy of the store once it has stored
/// the step: the new directory, its blobs, membership and temporal pages,
/// the carried blobs, the new lookup pages on the paths of the keys the
/// step archives or carries, and the new filter pages. The opening, carry
/// chunks, filter builds and prune steps are all checked. A read-back left
/// uncharged, charged as the bytes written (a split leaf's pages that hold
/// no added key are written, never read back), or sized on the index
/// before a prune edits it, fails here.
#[test]
fn a_step_charges_exactly_what_its_enqueue_reads_back() {
    let mut fx = opted(1193);
    fx.settle_at(days(1));
    let mut keys = Vec::new();
    let mut batch = 0;
    while keys.len() < 6_000 {
        let count = (6_000 - keys.len()).min(200);
        keys.extend(fx.allocate_batch(&format!("read-back:{batch}"), count));
        fx.commit_all();
        batch += 1;
    }
    // Pinned before the first line is drawn, so the cutting advance
    // carries them.
    let pins: Vec<(String, String)> = keys[..1_500]
        .iter()
        .map(|key| {
            (
                pin_of(&crate::ResourceTerminalRecordKeyV1::Outcome(key.clone())),
                "read-back".to_owned(),
            )
        })
        .collect();
    fx.set_pins(&pins);
    at_the_cutting_advance(&mut fx, &[]);
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1_024,
        max_read_bytes: Some(crate::MIN_RESOURCE_ARCHIVE_STEP_BYTES),
        max_write_bytes: Some(crate::MIN_RESOURCE_ARCHIVE_STEP_BYTES),
    };
    let mut kinds = BTreeSet::new();
    let mut open = true;
    loop {
        let state = fx.state();
        let pins = fx.run.pins();
        let Some((prepared, estimate)) = state
            .prepare_resource_archive_horizon_estimated(
                fx.candidate_limit,
                fx.budget,
                open,
                &fx.store,
                fx.now(),
                None,
                &pins,
            )
            .expect("prepare a horizon step")
        else {
            break;
        };
        let scratch = fx.store.deep_copy();
        prepared
            .store_and_verify(&scratch)
            .expect("the step verifies");
        let read_back: u64 = scratch
            .take_host_loads()
            .iter()
            .map(|((namespace, id), loads)| {
                loads
                    * scratch
                        .get(namespace, id)
                        .map_or(0, |bytes| bytes.len() as u64)
            })
            .sum();
        let step = prepared.horizon.as_ref().expect("a horizon step");
        let kind = if step.open.is_some() {
            "open"
        } else if step.prune_walk.is_some() {
            "prune"
        } else if !prepared.carried.is_empty() {
            "carry"
        } else if step.build.is_some() {
            "filter"
        } else {
            "other"
        };
        assert_eq!(
            estimate.read_back_bytes, read_back,
            "a {kind} step charged {} bytes of read-back for {read_back} read back \
             ({estimate:?})",
            estimate.read_back_bytes
        );
        kinds.insert(kind);
        let step = fx.apply_step(prepared);
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
        open = false;
    }
    for kind in ["open", "carry", "filter", "prune"] {
        assert!(kinds.contains(kind), "no {kind} step among {kinds:?}");
    }
}

/// Names for the S1 advance: seven names whose key digests share a
/// three-nibble prefix that no key in `taken` starts with, and two more
/// under that prefix whose fourth nibbles none of the seven has, in at
/// most six fourth nibbles in all. Returns the seven and the two.
///
/// Archived first, the seven fill one leaf of the index with 7 entries.
/// Selected in one step, the first of the two makes it 8 and the second
/// splits it 16 ways: the split leaves the seven's pages, which hold no
/// added key, unread, so the second key's lookup read-back is the new
/// interior page (at most 6 children) and the two keys' leaves less the
/// 8-entry leaf charged before it, negative by several hundred bytes.
fn steered_names(taken: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    const MOST_CHILDREN: usize = 6;
    let mut under: BTreeMap<String, BTreeMap<u8, Vec<String>>> = BTreeMap::new();
    for index in 0..400_000_u32 {
        let name = format!("s1:{index}");
        let digest =
            crate::resource_archive_lookup_key_digest(&outcome_key(&name)).expect("a key digest");
        if taken.contains(&digest[..3]) {
            continue;
        }
        let group = under.entry(digest[..3].to_owned()).or_default();
        group.entry(digest.as_bytes()[3]).or_default().push(name);
        if group.values().map(Vec::len).sum::<usize>() < 9 {
            continue;
        }
        // The seven from the fullest nibbles outside the two's.
        let seven = |outside: &[u8]| -> Option<(Vec<String>, usize)> {
            let mut rest: Vec<&Vec<String>> = group
                .iter()
                .filter(|(nibble, _)| !outside.contains(*nibble))
                .map(|(_, names)| names)
                .collect();
            rest.sort_by_key(|names| std::cmp::Reverse(names.len()));
            let mut chosen = Vec::new();
            let mut nibbles = 0;
            for names in rest {
                if chosen.len() == 7 {
                    break;
                }
                nibbles += 1;
                chosen.extend(names.iter().take(7 - chosen.len()).cloned());
            }
            (chosen.len() == 7).then_some((chosen, nibbles))
        };
        for (nibble, names) in group.iter() {
            if names.len() >= 2
                && let Some((chosen, nibbles)) = seven(&[*nibble])
                && nibbles < MOST_CHILDREN
            {
                return (chosen, names[..2].to_vec());
            }
        }
        for (first, first_names) in group.iter() {
            for (second, second_names) in group.range(first + 1..) {
                if let Some((chosen, nibbles)) = seven(&[*first, *second])
                    && nibbles + 1 < MOST_CHILDREN
                {
                    return (
                        chosen,
                        vec![first_names[0].clone(), second_names[0].clone()],
                    );
                }
            }
        }
    }
    panic!("no steered names among 400,000");
}

/// Steps the open or next advance and the prune pass its close opens until
/// no step is due, each prepared with the run's budget, and returns the
/// steps' count. Each step must prepare without an error (no `Overflow`),
/// keep an unforced step's charge within each byte limit set, charge
/// exactly the read-back its enqueue reads back from a copy of the store,
/// and apply.
fn checked_advance(fx: &mut Fx<CompactedCanwu>) -> usize {
    let mut open = true;
    let mut steps = 0;
    loop {
        let state = fx.state();
        let pins = fx.run.pins();
        let Some((prepared, estimate)) = state
            .prepare_resource_archive_horizon_estimated(
                fx.candidate_limit,
                fx.budget,
                open,
                &fx.store,
                fx.now(),
                None,
                &pins,
            )
            .unwrap_or_else(|error| panic!("step {steps} failed to prepare: {error:?}"))
        else {
            break;
        };
        if !estimate.forced {
            if let Some(limit) = fx.budget.max_read_bytes {
                assert!(
                    estimate.read_bytes + estimate.read_back_bytes - estimate.declined_read_bytes
                        <= limit,
                    "step {steps} passes the read limit ({estimate:?})"
                );
            }
            if let Some(limit) = fx.budget.max_write_bytes {
                assert!(
                    estimate.write_bytes <= limit,
                    "step {steps} passes the write limit ({estimate:?})"
                );
            }
        }
        let scratch = fx.store.deep_copy();
        prepared
            .store_and_verify(&scratch)
            .expect("the step verifies");
        let read_back: u64 = scratch
            .take_host_loads()
            .iter()
            .map(|((namespace, id), loads)| {
                loads
                    * scratch
                        .get(namespace, id)
                        .map_or(0, |bytes| bytes.len() as u64)
            })
            .sum();
        assert_eq!(
            estimate.read_back_bytes, read_back,
            "step {steps} charged {} bytes of read-back for {read_back} read back ({estimate:?})",
            estimate.read_back_bytes
        );
        let step = fx.apply_step(prepared);
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
        open = false;
        steps += 1;
    }
    steps
}

/// Fix round 1, S1, in a whole advance (CM Design's condition on H1/H2,
/// 2026-12-18). The unit test
/// `a_key_that_splits_a_leaf_of_an_added_key_charges_a_negative_read_back`
/// prices the case; this runs it through the planner, the enqueue and the
/// apply. 1,024 records archived at day 1 and seven more whose key
/// digests fill one leaf of the index with 7 entries ([`steered_names`]:
/// the digests are steered by choosing the names, so the case is reached by
/// construction, not by chance); at day H + 10 two records under that leaf
/// are hot when the first advance draws its line, and the step that
/// selects them prices the second at a negative lookup read-back share,
/// the leaf it splits holding the first. A second, cutting advance at
/// day 2H + 20 follows, with its prune pass.
///
/// With [`ResourceArchiveStepBudgetV1::suggested`] and again with both byte
/// limits `None`, every step of both advances prepares without an error
/// (no `Overflow`), keeps an unforced step's charge within the limits,
/// charges exactly the read-back its enqueue reads back, and applies; both
/// advances draw a line and close. A planner that sums the share unsigned
/// fails with `Overflow`; one that clamps it at 0 over-charges the
/// read-back of that step.
///
/// The fixture's records encode at about 800 bytes, and a selected unit
/// adds its membership and temporal elements, so the unit's whole
/// read-back stays positive here: the most a split gives back is about one
/// 8-entry leaf less an interior page and a leaf. The test prints the
/// smallest unit and the lowest share it saw.
#[test]
fn a_selected_key_that_splits_a_leaf_of_an_added_key_completes_its_advance() {
    use crate::horizon_step::{SELECTED_PROBE, SelectedProbe};
    use std::cell::Cell;

    let base_names = |batch: usize| (0..256).map(move |index| format!("s1-base:{batch}:{index}"));
    let taken: BTreeSet<String> = (0..4)
        .flat_map(base_names)
        .chain([filler_name(days(H_DAYS + 10))])
        .map(|name| {
            crate::resource_archive_lookup_key_digest(&outcome_key(&name)).expect("a key digest")
        })
        .chain((0..2_048).map(|sequence| {
            crate::resource_archive_lookup_key_digest(
                &crate::ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(sequence),
            )
            .expect("a receipt digest")
        }))
        .map(|digest| digest[..3].to_owned())
        .collect();
    let (seven, two) = steered_names(&taken);

    let unlimited = ResourceArchiveStepBudgetV1 {
        max_read_bytes: None,
        max_write_bytes: None,
        ..ResourceArchiveStepBudgetV1::suggested()
    };
    for budget in [ResourceArchiveStepBudgetV1::suggested(), unlimited] {
        let mut fx = opted(1194);
        fx.budget = budget;
        fx.settle_at(days(1));
        for batch in 0..4 {
            fx.allocate_batch(&format!("s1-base:{batch}"), 256);
            fx.commit();
            fx.commit_all();
        }
        for name in &seven {
            fx.allocate(name);
        }
        fx.commit_all();
        filler(&mut fx, days(H_DAYS + 10));
        for name in &two {
            fx.allocate(name);
        }
        SELECTED_PROBE.with(|probe| probe.set(SelectedProbe::EMPTY));
        let first = checked_advance(&mut fx);
        let probe = SELECTED_PROBE.with(Cell::get);
        println!(
            "{budget:?}: first advance {first} steps; selected keys: {} negative lookup \
             shares, lowest {} B; {} negative units; smallest unit {:?} B",
            probe.negative_lookup_shares,
            probe.lowest_lookup_share,
            probe.negative_units,
            probe.smallest_unit
        );
        assert!(first >= 1, "the first advance draws its line ({budget:?})");
        assert!(
            probe.negative_lookup_shares >= 1,
            "no selected key priced a negative lookup read-back share ({budget:?}, {probe:?}); \
             a key outside the steered names shares their prefix"
        );
        assert!(
            fx.horizon()
                .is_some_and(|horizon| horizon.advance.is_none() && horizon.prune.is_none()),
            "the first advance closed ({budget:?})"
        );

        fx.settle_at(days(H_DAYS + 40));
        fx.allocate_batch("s1-late", 64);
        fx.commit();
        fx.commit_all();
        fx.settle_at(days(2 * H_DAYS + 20));
        fx.allocate_batch("s1-hot", 64);
        let second = checked_advance(&mut fx);
        println!("{budget:?}: second advance and its prune pass {second} steps");
        assert!(
            second >= 1,
            "the second advance draws its line ({budget:?})"
        );
        assert!(
            fx.horizon()
                .is_some_and(|horizon| horizon.advance.is_none() && horizon.prune.is_none()),
            "the second advance and its prune pass closed ({budget:?})"
        );
    }
}

/// Code review r2, m3: a save whose prune cursor is not a key digest is
/// refused at restore, as an error, never by a panic at the next prepare or
/// enqueue. The root of a run with a prune pass open restores; the same
/// root with the cursor rewritten to a short, an empty, an upper-case or a
/// non-hex string is refused with `InvalidDomainRecord`, the restore error of
/// a tampered root. With a cursor shorter than a child's prefix, the walk
/// that would have read it sliced past its end.
#[test]
fn a_root_with_a_malformed_prune_cursor_is_refused_at_restore() {
    let mut fx = opted(1192);
    at_the_cutting_advance(&mut fx, &["cursor:a", "cursor:b"]);
    let steps = fx.advance(None);
    assert!(
        steps.last().is_some_and(fixture::Step::closes),
        "the advance closes"
    );
    let state = fx.state();
    assert!(
        state
            .archive_horizon
            .as_ref()
            .is_some_and(|horizon| horizon.prune.is_some()),
        "the close opens a prune pass"
    );
    let records = state.into_records().expect("the root persists");
    let root_reference = crate::resource_runtime_reference().into_untyped();
    let restore = |records: &[canwu_api::DomainRecord]| {
        let (roots, buckets): (Vec<_>, Vec<_>) = records
            .iter()
            .partition(|record| record.reference == root_reference);
        ResourceState::from_records(roots[0], buckets).map(|_| ())
    };
    restore(&records).expect("the untouched root restores");
    let root_at = records
        .iter()
        .position(|record| record.reference == root_reference)
        .expect("a live root");
    let with_cursor = |cursor: &str| {
        let mut forged = records.clone();
        forged[root_at].payload["archive_horizon"]["prune"]["cursor"] = serde_json::json!(cursor);
        forged
    };
    let digest = "0".repeat(64);
    restore(&with_cursor(&digest)).expect("a key digest is a cursor");
    for cursor in ["a", "", &"A".repeat(64), &"g".repeat(64), &"0".repeat(65)] {
        let error = restore(&with_cursor(cursor)).expect_err("a malformed cursor is refused");
        assert_eq!(
            error.code,
            canwu_api::ErrorCode::InvalidDomainRecord,
            "{cursor:?}"
        );
        assert!(
            error.message.contains("prune cursor"),
            "{cursor:?}: {error:?}"
        );
    }
}
