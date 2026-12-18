//! G-140 (resource archive horizon), CM Design's ruling D2 (7): a durable
//! save that carries archive horizon state loads, and the loaded run goes on
//! exactly as the run that was never saved.
//!
//! CM's saves are continuation snapshots loaded mid-campaign. The kernel
//! validates every plugin's records at each restore as it does at a new
//! run's activation, so a refusal of "a root activated with horizon state"
//! would refuse every such save; the fix pass removed that refusal.
//!
//! Each case drives one run to a save point, saves it (the host's month-end
//! save: drops, seal, release, continuation checkpoint with its hash), loads
//! the save onto a copy of the store with the verified load, checks it with
//! `check_resource_archive_restore`, and then drives the loaded run and the
//! unbroken run through the same rest of the script: the state hash and the
//! boundary head hash agree at the end. The save points are:
//!
//! - after the first line was drawn and its prune pass ended;
//! - in the middle of a moving advance (one carried record a step, three
//!   pinned records to carry), with the advance open;
//! - after that advance closed and moved the cut, with its prune pass open.
//!
//! A full-history arm saves a `Canwu` through `snapshot_json` and loads it
//! with `from_snapshot_json_with_plugins`, mid-advance.
//!
//! Why it fails on a wrong build: a root with horizon state refused at
//! activation fails every load's `expect`; a save that loses any horizon
//! field (the open advance's cursor, the staged filter, the prune cursor)
//! makes the loaded run's next step differ, and the hashes differ.
//!
//! **Unconfirmed until the first run** (the package rules allow compiling
//! only): that the second and third save points find the advance and the
//! prune pass open, which the case asserts.
//!
//! The last two tests are CM Design's ruling on the carry set, (a): an open
//! advance keeps its carry set in the root's horizon state, and a step takes
//! its chunk from it. Pins, unpins, ordinary commits, carry steps and prune
//! steps run in mixed order through two moving advances, and after every
//! boundary the kept set equals the one recomputed from the run's pins and
//! the index, and the restore check (which recomputes it from the pins it
//! keeps) passes. The run is saved in the middle of the first advance,
//! through a continuation checkpoint in one test and a full snapshot in the
//! other; the loaded run keeps the same set and goes on exactly as the
//! unbroken one, checked after every boundary too. A kept set a commit or a
//! reconcile left stale (a carried key still leaving, an archived key still
//! unresolved, an unpinned key still kept, a newly pinned key not placed)
//! fails the comparison at that boundary.
//!
//! The gap arm (CM Design's acceptance of the load-check deviation): the
//! report phase that reconciles the kept set is event-driven, so it does
//! not run in a boundary with no admitted ingress and no admitted events.
//! The holder's own daily system pins a hot record in exactly such a
//! boundary, and the run is saved right there, through a continuation
//! checkpoint and through a full snapshot. The kept set then lags the run's
//! pins by that one pin; the load check, which compares the kept set with
//! the index, passes; the loaded run goes on exactly as the unbroken one;
//! and the next boundary with work (it admits the holding's event)
//! reconciles the kept set to the one recomputed from the run's pins.

#![allow(clippy::too_many_lines)]

#[allow(dead_code, clippy::missing_panics_doc, clippy::must_use_candidate)]
mod support_g140;

use canwu_api::{Canwu, CompactedCanwu, SimDuration};
use canwu_resource::*;
use std::sync::Arc;
use support_g140::*;

/// `H`, in days.
const H_DAYS: i64 = 180;
/// The names archived at day 1; the first three are pinned and carried.
const NAMES: [&str; 4] = ["save:a", "save:b", "save:c", "save:d"];

/// Where a case saves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SavePoint {
    AfterFirstLine,
    MidAdvance,
    PruneOpen,
}

/// A compacted run with the opt-in and its own store; each horizon step
/// carries at most one record, so the carry of three takes three steps.
fn opted(seed: u64) -> Fx<CompactedCanwu> {
    let store = Store::default();
    let mut fx = Fx::new(
        compact_run(seed, world(limits(Some(SimDuration::days(H_DAYS)))), &store),
        store,
    );
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    fx
}

/// One filler operation and the commits that archive it, at `at`.
fn filler<H: Host>(fx: &mut Fx<H>, at: canwu_api::SimTime) {
    fx.settle_at(at);
    let name = format!("filler:{}", at.as_minutes());
    fx.allocate(&name);
    fx.commit_all();
}

/// The script up to the first line: records archived and pinned at day 1,
/// the first (no-move) advance at day H + 10 and its prune pass, and a
/// filler at day H + 40.
fn to_first_line<H: Host>(fx: &mut Fx<H>) {
    fx.settle_at(days(1));
    for name in NAMES {
        fx.allocate(name);
    }
    fx.commit_all();
    let pins: Vec<_> = NAMES[..3]
        .iter()
        .map(|name| (pin_of(&outcome_key(name)), "project".to_owned()))
        .collect();
    fx.set_pins(&pins);
    filler(fx, days(H_DAYS + 10));
    assert!(!fx.advance(None).is_empty(), "a first line can be drawn");
    fx.prune_all();
    filler(fx, days(H_DAYS + 40));
}

/// Opens the first moving advance at day 2H + 20 with its first step.
fn open_moving_advance<H: Host>(fx: &mut Fx<H>) {
    fx.settle_at(days(2 * H_DAYS + 20));
    let first = fx.step(true, None).expect("the moving advance opens");
    assert!(first.applied(), "{:?}", first.receipt.horizon_refusal);
}

/// Steps an open advance until it closes.
fn close_advance<H: Host>(fx: &mut Fx<H>) {
    while fx
        .horizon()
        .is_some_and(|horizon| horizon.advance.is_some())
    {
        let step = fx
            .step(false, None)
            .expect("an open advance has a next step");
        assert!(step.applied(), "{:?}", step.receipt.horizon_refusal);
    }
}

/// The rest of the script after the moving advance closed: its prune pass,
/// more archived work, and a second moving advance with its pass.
fn after_the_cut<H: Host>(fx: &mut Fx<H>) {
    fx.prune_all();
    filler(fx, days(2 * H_DAYS + 40));
    fx.settle_at(days(3 * H_DAYS + 30));
    fx.advance(None);
    fx.prune_all();
    filler(fx, days(3 * H_DAYS + 40));
}

/// Loads `save` onto a copy of `fx`'s store, checks the restore, and
/// returns the loaded run with `fx`'s host bookkeeping.
fn load(fx: &Fx<CompactedCanwu>, save: &Save) -> Fx<CompactedCanwu> {
    let store = fx.store.deep_copy();
    let run = save
        .restore(&store)
        .expect("a durable save carrying horizon state loads");
    check_resource_archive_restore(&run, &store, &store.floor())
        .expect("the loaded run's store holds what the save needs");
    let mut loaded = Fx::new(run, store);
    loaded.requests = fx.requests;
    loaded.control = fx.control.clone();
    loaded.pending_drops = fx.pending_drops.clone();
    loaded.budget = fx.budget;
    loaded.candidate_limit = fx.candidate_limit;
    loaded
}

/// Drives the loaded run and the unbroken run from `point` to the end of
/// the script.
fn finish<H: Host>(fx: &mut Fx<H>, point: SavePoint) {
    match point {
        SavePoint::AfterFirstLine => {
            open_moving_advance(fx);
            close_advance(fx);
        }
        SavePoint::MidAdvance => close_advance(fx),
        SavePoint::PruneOpen => {}
    }
    after_the_cut(fx);
}

/// CM Design's D2 (7) on the compacted run; see the file's documentation.
#[test]
fn a_continuation_save_with_horizon_state_loads_and_continues_exactly() {
    for (seed, point) in [
        (1471, SavePoint::AfterFirstLine),
        (1472, SavePoint::MidAdvance),
        (1473, SavePoint::PruneOpen),
    ] {
        let mut fx = opted(seed);
        to_first_line(&mut fx);
        if point != SavePoint::AfterFirstLine {
            open_moving_advance(&mut fx);
        }
        if point == SavePoint::PruneOpen {
            close_advance(&mut fx);
        }
        let horizon = fx.horizon().expect("the save carries horizon state");
        match point {
            SavePoint::AfterFirstLine => assert!(horizon.line.is_some()),
            SavePoint::MidAdvance => assert!(
                horizon.advance.is_some(),
                "the save is taken with the advance open"
            ),
            SavePoint::PruneOpen => assert!(
                horizon.advance.is_none() && horizon.prune.is_some(),
                "the save is taken with the prune pass open"
            ),
        }

        let save = fx.save();
        let mut loaded = load(&fx, &save);
        assert_eq!(loaded.run.state_hash(), fx.run.state_hash(), "{point:?}");
        assert_eq!(loaded.horizon(), fx.horizon(), "{point:?}");

        finish(&mut fx, point);
        finish(&mut loaded, point);
        assert_eq!(
            loaded.run.state_hash(),
            fx.run.state_hash(),
            "{point:?}: the loaded run continues as the unbroken one"
        );
        assert_eq!(loaded.run.head_hash(), fx.run.head_hash(), "{point:?}");
        assert_eq!(loaded.state(), fx.state(), "{point:?}");
    }
}

/// CM Design's D2 (7) on a full-history run saved as a snapshot, mid-advance.
#[test]
fn a_full_history_snapshot_with_horizon_state_loads_and_continues_exactly() {
    let store = Store::default();
    let mut fx = Fx::new(
        full_run(1474, world(limits(Some(SimDuration::days(H_DAYS)))), &store),
        store,
    );
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    to_first_line(&mut fx);
    open_moving_advance(&mut fx);
    assert!(
        fx.horizon()
            .is_some_and(|horizon| horizon.advance.is_some()),
        "the snapshot is taken with the advance open"
    );

    let json = fx.run.snapshot_json().expect("snapshot");
    let store = fx.store.deep_copy();
    let mut run = Canwu::from_snapshot_json_with_plugins(&json, &plugins())
        .expect("a snapshot carrying horizon state loads");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let mut loaded = Fx::new(run, store);
    loaded.requests = fx.requests;
    loaded.control = fx.control.clone();
    loaded.pending_drops = fx.pending_drops.clone();
    loaded.budget = fx.budget;
    loaded.candidate_limit = fx.candidate_limit;
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());

    finish(&mut fx, SavePoint::MidAdvance);
    finish(&mut loaded, SavePoint::MidAdvance);
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    assert_eq!(loaded.run.head_hash(), fx.run.head_hash());
    assert_eq!(loaded.state(), fx.state());
}

/// The open advance's kept carry set, after asserting that it equals the
/// one recomputed from the run's pins and that the restore check passes.
fn kept_carry<H: Host>(fx: &Fx<H>, what: &str) -> Option<ResourceArchiveCarryV1> {
    let state = fx.state();
    let kept = state
        .archive_horizon
        .as_ref()
        .and_then(|horizon| horizon.advance.as_ref())
        .map(|advance| advance.carry.clone());
    let recomputed = recompute_resource_archive_carry(&state, &fx.store, &fx.run.pins())
        .unwrap_or_else(|error| panic!("{what}: recompute: {error}"));
    assert_eq!(
        kept, recomputed,
        "{what}: the kept carry set is the recomputed one"
    );
    check_resource_archive_restore(&fx.run, &fx.store, &fx.store.floor())
        .unwrap_or_else(|error| panic!("{what}: restore check: {error:?}"));
    kept
}

/// Sets the holder's pins (one boundary) and checks the kept set.
fn pin_checked<H: Host>(fx: &mut Fx<H>, names: &[&str], extra: &[&str], what: &str) {
    let pins: Vec<_> = names
        .iter()
        .map(|name| (pin_of(&outcome_key(name)), "carry".to_owned()))
        .chain(
            extra
                .iter()
                .map(|key| ((*key).to_owned(), "carry".to_owned())),
        )
        .collect();
    fx.set_pins(&pins);
    kept_carry(fx, what);
}

/// One horizon step, checked after both of its boundaries (the step's and
/// its retention acknowledgement's). The superseded pages are not dropped.
fn step_checked<H: Host>(fx: &mut Fx<H>, open: bool, what: &str) -> Option<Step> {
    let prepared = fx.prepare_step(open, None)?;
    let ingress =
        enqueue_resource_archive(&mut fx.run, &prepared, &fx.store).expect("the step enqueues");
    fx.settle();
    kept_carry(fx, what);
    let receipt = fx.receipt_of(&ingress.retention_handle_id);
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &ingress)
        .expect("the retention finalizes");
    fx.settle();
    kept_carry(fx, what);
    let step = Step { prepared, receipt };
    assert!(step.applied(), "{what}: {:?}", step.receipt.horizon_refusal);
    Some(step)
}

/// One ordinary commit of every hot candidate, checked after both of its
/// boundaries.
fn commit_checked<H: Host>(fx: &mut Fx<H>, what: &str) {
    let hot = fx.state();
    let count = hot
        .terminal_archive_candidates
        .len()
        .min(fx.candidate_limit);
    let prepared = hot
        .prepare_resource_archive(count, &fx.store)
        .expect("prepare an ordinary commit");
    let ingress =
        enqueue_resource_archive(&mut fx.run, &prepared, &fx.store).expect("the commit enqueues");
    fx.settle();
    kept_carry(fx, what);
    finalize_resource_archive_retention(&mut fx.run, &fx.store, &ingress)
        .expect("the retention finalizes");
    fx.settle();
    kept_carry(fx, what);
}

/// The outcome name of the filler at `day`.
fn filler_name(day: i64) -> String {
    format!("filler:{}", days(day).as_minutes())
}

/// A pin key that is no lookup digest: placed unresolved, never looked up.
const NOT_A_DIGEST: &str = "not-a-digest";

/// The carry script up to its save point, in the first moving advance:
/// the advance opens (carrying `save:a`), `save:b` is unpinned, `save:d`
/// (behind the line) and a hot record are pinned, an ordinary commit
/// archives the hot record, and a pin that is no digest is added.
fn carry_before_save<H: Host>(fx: &mut Fx<H>) {
    to_first_line(fx);
    assert!(kept_carry(fx, "before the moving advance").is_none());
    fx.settle_at(days(2 * H_DAYS + 20));
    step_checked(fx, true, "the moving advance opens").expect("it opens");
    let kept = kept_carry(fx, "opened").expect("the advance is open");
    assert_eq!(
        kept.leaving.len() + kept.staying.len(),
        3,
        "the three pinned records are placed: {kept:?}"
    );
    pin_checked(fx, &["save:a", "save:c"], &[], "save:b unpinned");
    pin_checked(fx, &["save:a", "save:c", "save:d"], &[], "save:d pinned");
    let kept = kept_carry(fx, "save:d pinned").expect("open");
    assert!(
        kept.leaving.contains_key(&pin_of(&outcome_key("save:d"))),
        "a record behind the target pinned during the advance is to carry: {kept:?}"
    );
    fx.allocate("carry:hot");
    kept_carry(fx, "a hot record exists");
    pin_checked(
        fx,
        &["save:a", "save:c", "save:d", "carry:hot"],
        &[],
        "a hot record pinned",
    );
    let hot = pin_of(&outcome_key("carry:hot"));
    let kept = kept_carry(fx, "hot pinned").expect("open");
    assert!(kept.unresolved.contains(&hot), "{kept:?}");
    commit_checked(fx, "an ordinary commit archives the hot record");
    let kept = kept_carry(fx, "hot archived").expect("open");
    assert!(kept.staying.contains(&hot), "{kept:?}");
    pin_checked(
        fx,
        &["save:a", "save:c", "save:d", "carry:hot"],
        &[NOT_A_DIGEST],
        "a pin that is no digest",
    );
    let kept = kept_carry(fx, "no digest").expect("open");
    assert!(kept.unresolved.contains(NOT_A_DIGEST), "{kept:?}");
}

/// The carry script after its save point: the first advance steps to its
/// close, `save:c` is unpinned once carried, and a second advance opens
/// with the first close's prune pass still open, carrying the pinned day
/// H + 10 filler while it prunes, then its own pass runs to its end.
fn carry_after_save<H: Host>(fx: &mut Fx<H>) {
    let mut carried_c = false;
    while fx
        .horizon()
        .is_some_and(|horizon| horizon.advance.is_some())
    {
        let step = step_checked(fx, false, "the first advance steps").expect("a step");
        if !carried_c && step.prepared.carried.contains(&outcome_key("save:c")) {
            carried_c = true;
            pin_checked(
                fx,
                &["save:a", "save:d", "carry:hot"],
                &[NOT_A_DIGEST],
                "save:c unpinned once carried",
            );
        }
    }
    assert!(
        fx.horizon().is_some_and(|horizon| horizon.prune.is_some()),
        "the moving close opens a prune pass"
    );
    filler(fx, days(2 * H_DAYS + 40));
    kept_carry(fx, "filler");
    let filler_h10 = filler_name(H_DAYS + 10);
    pin_checked(
        fx,
        &["save:a", "save:d", "carry:hot", filler_h10.as_str()],
        &[NOT_A_DIGEST],
        "the day H + 10 filler pinned",
    );
    fx.settle_at(days(3 * H_DAYS + 30));
    kept_carry(fx, "day 3H + 30");
    let opening = step_checked(fx, true, "the second advance opens").expect("it opens");
    assert!(
        opening
            .prepared
            .horizon
            .as_ref()
            .is_some_and(|step| step.prune_walk.is_some()),
        "the opening step prunes too"
    );
    let mut leaving_seen = !opening.prepared.carried.is_empty();
    while fx
        .horizon()
        .is_some_and(|horizon| horizon.advance.is_some())
    {
        leaving_seen |=
            kept_carry(fx, "second advance").is_some_and(|kept| !kept.leaving.is_empty());
        step_checked(fx, false, "the second advance steps").expect("a step");
    }
    assert!(
        leaving_seen,
        "the second advance carried the pinned day H + 10 filler"
    );
    while fx.horizon().is_some_and(|horizon| horizon.prune.is_some()) {
        step_checked(fx, false, "the second pass prunes").expect("a step");
    }
    assert!(kept_carry(fx, "the end").is_none());
}

/// CM Design's ruling on the carry set, (a), through a continuation save in
/// the middle of the first advance.
#[test]
fn the_kept_carry_set_is_the_recomputed_one_after_every_boundary() {
    let mut fx = opted(1475);
    carry_before_save(&mut fx);
    let save = fx.save();
    let mut loaded = load(&fx, &save);
    assert_eq!(
        kept_carry(&loaded, "loaded"),
        kept_carry(&fx, "saved"),
        "the loaded run keeps the saved set"
    );
    carry_after_save(&mut fx);
    carry_after_save(&mut loaded);
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    assert_eq!(loaded.run.head_hash(), fx.run.head_hash());
    assert_eq!(loaded.state(), fx.state());
}

/// CM Design's ruling on the carry set, (a), through a full-history
/// snapshot in the middle of the first advance.
#[test]
fn the_kept_carry_set_survives_a_full_snapshot() {
    let store = Store::default();
    let mut fx = Fx::new(
        full_run(1476, world(limits(Some(SimDuration::days(H_DAYS)))), &store),
        store,
    );
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    carry_before_save(&mut fx);
    let json = fx.run.snapshot_json().expect("snapshot");
    let store = fx.store.deep_copy();
    let mut run = Canwu::from_snapshot_json_with_plugins(&json, &plugins())
        .expect("a snapshot carrying a kept carry set loads");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let mut loaded = Fx::new(run, store);
    loaded.requests = fx.requests;
    loaded.control = fx.control.clone();
    loaded.pending_drops = fx.pending_drops.clone();
    loaded.budget = fx.budget;
    loaded.candidate_limit = fx.candidate_limit;
    assert_eq!(
        kept_carry(&loaded, "loaded"),
        kept_carry(&fx, "saved"),
        "the loaded run keeps the saved set"
    );
    carry_after_save(&mut fx);
    carry_after_save(&mut loaded);
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    assert_eq!(loaded.run.head_hash(), fx.run.head_hash());
    assert_eq!(loaded.state(), fx.state());
}

/// The gap arm up to its save point: in the first moving advance, a hot
/// record is allocated and the holder asked to hold it from `due`; quiet
/// boundaries run until one emits no event; then the daily boundary at
/// `due`, with no due ingress and no admitted event, admits the holding.
/// Returns the gap's pin key. Asserts the gap: the kept set does not place
/// the new pin, the recomputed one does, and the restore check passes.
fn into_the_gap<H: Host>(fx: &mut Fx<H>) -> String {
    carry_before_save(fx);
    fx.allocate("gap:hot");
    kept_carry(fx, "gap: the hot record");
    let gap = outcome_key("gap:hot");
    let due = fx.now() + SimDuration::hours(2);
    fx.request_holding("gap", std::slice::from_ref(&gap), "gap", due);
    kept_carry(fx, "gap: the holding request");
    let mut quiet = false;
    for _ in 0..4 {
        let at = fx.now() + SimDuration::minutes(10);
        quiet = fx.settle_at(at).emitted_events.is_empty();
        kept_carry(fx, "gap: a quiet boundary");
        if quiet {
            break;
        }
    }
    assert!(quiet, "a boundary before the gap emits no event");
    assert!(
        fx.run.pending_ingress().all(|record| record.due_at > due),
        "no ingress is due in the gap boundary"
    );
    let events = fx.run.all_events().len();
    fx.settle_daily_at(due);
    assert_eq!(
        holding_events(&fx.run.all_events()[events..]),
        vec![("gap".to_owned(), true)],
        "the holder's daily system pins the hot record in the gap"
    );
    let pin = pin_of(&gap);
    let state = fx.state();
    let kept = state
        .archive_horizon
        .as_ref()
        .and_then(|horizon| horizon.advance.as_ref())
        .map(|advance| advance.carry.clone())
        .expect("the gap falls inside the open advance");
    assert!(
        !kept.leaving.contains_key(&pin)
            && !kept.staying.contains(&pin)
            && !kept.unresolved.contains(&pin),
        "no reconcile ran in the gap boundary: {kept:?}"
    );
    let recomputed = recompute_resource_archive_carry(&state, &fx.store, &fx.run.pins())
        .expect("recompute")
        .expect("open");
    assert!(
        recomputed.unresolved.contains(&pin),
        "the run's pins hold the gap pin: {recomputed:?}"
    );
    assert_ne!(kept, recomputed, "the kept set lags by the gap pin");
    check_resource_archive_restore(&fx.run, &fx.store, &fx.store.floor())
        .expect("the load check passes on a kept set one boundary behind");
    pin
}

/// The gap arm after its save point: the next boundary with work (it
/// admits the holding's event) reconciles the kept set, which then places
/// the gap pin; then the rest of the carry script.
fn out_of_the_gap<H: Host>(fx: &mut Fx<H>, pin: &str) {
    fx.settle();
    let kept = kept_carry(fx, "gap: the next boundary with work").expect("open");
    assert!(
        kept.unresolved.contains(pin),
        "the next boundary with work places the gap pin: {kept:?}"
    );
    carry_after_save(fx);
}

/// The gap arm through a continuation save taken in the gap.
#[test]
fn a_save_in_the_reconcile_gap_loads_and_catches_up() {
    let mut fx = opted(1477);
    let pin = into_the_gap(&mut fx);
    let saved = fx.state();
    let save = fx.save();
    let mut loaded = load(&fx, &save);
    assert_eq!(loaded.state(), saved, "the save keeps the lagging set");
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    out_of_the_gap(&mut fx, &pin);
    out_of_the_gap(&mut loaded, &pin);
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    assert_eq!(loaded.run.head_hash(), fx.run.head_hash());
    assert_eq!(loaded.state(), fx.state());
}

/// The gap arm through a full snapshot taken in the gap.
#[test]
fn a_snapshot_in_the_reconcile_gap_loads_and_catches_up() {
    let store = Store::default();
    let mut fx = Fx::new(
        full_run(1478, world(limits(Some(SimDuration::days(H_DAYS)))), &store),
        store,
    );
    fx.budget = ResourceArchiveStepBudgetV1 {
        max_records: 1,
        max_read_bytes: None,
        max_write_bytes: None,
    };
    let pin = into_the_gap(&mut fx);
    let json = fx.run.snapshot_json().expect("snapshot");
    let store = fx.store.deep_copy();
    let mut run = Canwu::from_snapshot_json_with_plugins(&json, &plugins())
        .expect("a snapshot taken in the gap loads");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    check_resource_archive_restore(&run, &store, &store.floor())
        .expect("the load check passes in the gap");
    let mut loaded = Fx::new(run, store);
    loaded.requests = fx.requests;
    loaded.control = fx.control.clone();
    loaded.pending_drops = fx.pending_drops.clone();
    loaded.budget = fx.budget;
    loaded.candidate_limit = fx.candidate_limit;
    assert_eq!(
        loaded.state(),
        fx.state(),
        "the snapshot keeps the lagging set"
    );
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    out_of_the_gap(&mut fx, &pin);
    out_of_the_gap(&mut loaded, &pin);
    assert_eq!(loaded.run.state_hash(), fx.run.state_hash());
    assert_eq!(loaded.run.head_hash(), fx.run.head_hash());
    assert_eq!(loaded.state(), fx.state());
}
