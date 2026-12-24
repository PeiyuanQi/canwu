//! The record change index (gap G-129): which records of a kind changed
//! since a boundary, read by a system without retained evidence.

use super::*;

const KINDS: u64 = 50;
/// Changes each boundary commits, one per slot.
const SLOTS: u64 = 50;
/// The quiet kind changes only up to this boundary.
const QUIET_KIND: u64 = 49;
const QUIET_UNTIL: u64 = 20;
const PAGE: usize = 37;

fn kind(index: u64) -> DomainRecordKind {
    DomainRecordKind::new("fixture.changes", format!("kind-{index:02}"))
}

fn all_kinds() -> Vec<DomainRecordKind> {
    (0..KINDS).map(kind).collect()
}

fn read_keys(kinds: &[DomainRecordKind]) -> Vec<StateKey> {
    kinds.iter().map(records::record_state_key).collect()
}

/// The kind slot `slot` changes at `boundary`. Three is prime to 49 and 50,
/// so each slot cycles through every kind; after `QUIET_UNTIL` the quiet
/// kind is left out.
fn slot_kind(boundary: u64, slot: u64) -> DomainRecordKind {
    let kinds = if boundary <= QUIET_UNTIL {
        KINDS
    } else {
        KINDS - 1
    };
    kind((boundary * 3 + slot) % kinds)
}

/// Each slot walks its record through create, update, retire, and delete,
/// then starts a new identity, so every operation occurs.
fn change_fixture_records(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let boundary = context.boundary_id.get();
    let mut directives = Vec::new();
    for slot in 0..SLOTS {
        let kind = slot_kind(boundary, slot);
        let mut generation = 0_u64;
        let mutation = loop {
            let reference = DomainRecordRef {
                kind: kind.clone(),
                id: format!("slot-{slot:02}-{generation}"),
            };
            let draft = DomainRecordDraft {
                reference: reference.clone(),
                payload: serde_json::json!({ "boundary": boundary }),
                references: Vec::new(),
            };
            let Some(record) = view.domain_record(&reference)? else {
                break DomainRecordMutation::Create { record: draft };
            };
            match record.lifecycle {
                DomainRecordLifecycle::Active if record.version == 1 => {
                    break DomainRecordMutation::Update {
                        record: draft,
                        expected_version: record.version,
                    };
                }
                DomainRecordLifecycle::Active => {
                    break DomainRecordMutation::Retire {
                        record: reference,
                        expected_version: record.version,
                        successor: None,
                    };
                }
                DomainRecordLifecycle::Retired { .. } => {
                    break DomainRecordMutation::Delete {
                        record: reference,
                        expected_version: record.version,
                    };
                }
                DomainRecordLifecycle::Deleted { .. } => generation += 1,
            }
        };
        directives.push(BoundaryDirective::MutateRecord {
            mutation,
            summary: "Change a fixture record".to_owned(),
        });
    }
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

/// The window of the run whose reader system checks its own reads.
const READER_WINDOW: u32 = 5;

/// A boundary system's own reads, checked inside boundary `N` of a run with
/// window [`READER_WINDOW`]: the oldest since the window covers
/// (`N - 1 - window`) answers and one older is refused; a page since
/// `N - 2` holds boundary `N - 1`'s fifty changes and nothing of boundary
/// `N`, which is being settled. A failed check fails the boundary.
fn read_own_changes(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let boundary = context.boundary_id.get();
    let window = u64::from(READER_WINDOW);
    let check = |holds: bool, what: &str| {
        if holds {
            Ok(())
        } else {
            Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!("record change reader, boundary {boundary}: {what}"),
            ))
        }
    };
    if boundary < window + 3 {
        return Ok(BoundaryProposal::default());
    }
    let latest = BoundaryId::new(boundary - 1);
    let oldest = BoundaryId::new(boundary - 1 - window);
    let listed = view.domain_record_kinds_changed(oldest)?;
    check(
        listed.through == latest,
        "the oldest since reaches the latest boundary",
    )?;
    view.domain_record_changes_of_kind(&kind(0), oldest, None, PAGE)?;
    let older = BoundaryId::new(oldest.get() - 1);
    for read in [
        view.domain_record_kinds_changed(older).map(|_| ()),
        view.domain_record_changes_of_kind(&kind(0), older, None, PAGE)
            .map(|_| ()),
    ] {
        check(
            read.is_err_and(|error| error.code == ErrorCode::RecordChangeWindowExceeded),
            "one boundary older than the window is refused",
        )?;
    }
    let since = BoundaryId::new(boundary - 2);
    let mut seen = 0_usize;
    for kind in all_kinds() {
        let page = view.domain_record_changes_of_kind(&kind, since, None, PAGE)?;
        check(
            page.through == latest
                && page.next.is_none()
                && page.changes.iter().all(|entry| entry.boundary == latest),
            "a page since the boundary before last holds only the last boundary",
        )?;
        seen += page.changes.len();
    }
    check(
        u64::try_from(seen).is_ok_and(|seen| seen == SLOTS),
        "the last boundary's changes are all listed",
    )?;
    let page = view.domain_record_changes_of_kind(&kind(0), latest, None, PAGE)?;
    check(
        page.changes.is_empty() && page.through == latest,
        "the boundary being settled lists nothing",
    )?;
    check(
        view.domain_record_kinds_changed(context.boundary_id)
            .is_err_and(|error| error.code == ErrorCode::ValueOutOfRange),
        "the boundary being settled is after the latest settled boundary",
    )?;
    Ok(BoundaryProposal::default())
}

/// The fixture plugin: fifty record kinds, a system that changes fifty
/// records a boundary, change reads declared for the first `watched` kinds,
/// and, with `reader`, a later system that checks its own reads.
pub(super) struct RecordChangePlugin {
    watched: u64,
    reader: bool,
}

/// Every kind declared for change reads.
pub(super) const ALL_WATCHED: RecordChangePlugin = RecordChangePlugin {
    watched: KINDS,
    reader: false,
};

/// Change reads of half the kinds.
const HALF_WATCHED: RecordChangePlugin = RecordChangePlugin {
    watched: 25,
    reader: false,
};

/// Every kind, and the reader system.
const WITH_READER: RecordChangePlugin = RecordChangePlugin {
    watched: KINDS,
    reader: true,
};

impl SimulationPlugin for RecordChangePlugin {
    fn name(&self) -> &'static str {
        "fixture-record-changes"
    }

    fn version(&self) -> &'static str {
        "test-v1"
    }

    fn semantic_hash(&self) -> &'static str {
        match (self.watched == KINDS, self.reader) {
            (true, false) => "00000000000000000000000000000000000000000000000000000000000001c9",
            (false, _) => "00000000000000000000000000000000000000000000000000000000000001ca",
            (true, true) => "00000000000000000000000000000000000000000000000000000000000001cb",
        }
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        for kind in all_kinds() {
            registrar
                .register_record_schema(DomainRecordSchema::new(kind, DomainRecordClass::Record))?;
        }
        let mut system = BoundarySystemContract::new(
            "change-fixture-records",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        system.reads = read_keys(&all_kinds());
        system.writes = system.reads.clone();
        system.record_change_reads = (0..self.watched).map(kind).collect();
        registrar.register_boundary_system(system, change_fixture_records)?;
        if self.reader {
            let mut reader = BoundarySystemContract::new(
                "read-own-changes",
                BoundaryPhase::StrategicAggregation,
                SystemCadence::Daily,
            );
            reader.reads = read_keys(&all_kinds());
            reader.record_change_reads = all_kinds();
            registrar.register_boundary_system(reader, read_own_changes)?;
        }
        Ok(())
    }
}

/// Inside boundary N of a run whose other plugin indexes every kind, a
/// system with the state read of every kind but a change read of kind 1
/// only: its page of kind 0 is refused, its page of kind 1 answers, and its
/// changed kinds name kind 1 alone. A failed check fails the boundary.
fn read_without_own_change_read(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let boundary = context.boundary_id.get();
    if boundary < 3 {
        return Ok(BoundaryProposal::default());
    }
    let fail = |what: &str| {
        Err(CanwuError::new(
            ErrorCode::InvalidBoundary,
            format!("record change bystander, boundary {boundary}: {what}"),
        ))
    };
    let since = BoundaryId::new(boundary - 2);
    if !view
        .domain_record_changes_of_kind(&kind(0), since, None, PAGE)
        .is_err_and(|error| error.code == ErrorCode::UndeclaredStateRead)
    {
        return fail("a kind another plugin indexes is refused without the reader's change read");
    }
    if view
        .domain_record_changes_of_kind(&kind(1), since, None, PAGE)?
        .changes
        .is_empty()
    {
        return fail("the declared kind pages the last boundary's change");
    }
    if view.domain_record_kinds_changed(since)?.kinds != [kind(1)] {
        return fail("the changed kinds name only the reader's own change reads");
    }
    Ok(BoundaryProposal::default())
}

/// A second plugin: one boundary system that reads every kind's state but
/// declares a change read of kind 1 only.
struct BystanderPlugin;

impl SimulationPlugin for BystanderPlugin {
    fn name(&self) -> &'static str {
        "fixture-record-changes-bystander"
    }

    test_plugin_identity!("00000000000000000000000000000000000000000000000000000000000001cd");

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut system = BoundarySystemContract::new(
            "read-without-own-change-read",
            BoundaryPhase::StrategicAggregation,
            SystemCadence::Daily,
        );
        system.reads = read_keys(&all_kinds());
        system.record_change_reads = vec![kind(1)];
        registrar.register_boundary_system(system, read_without_own_change_read)
    }
}

/// A plugin whose system declares a change read without the kind's read.
struct UnreadChangeReadPlugin;

impl SimulationPlugin for UnreadChangeReadPlugin {
    fn name(&self) -> &'static str {
        "fixture-unread-change-read"
    }

    test_plugin_identity!("00000000000000000000000000000000000000000000000000000000000001cc");

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        registrar
            .register_record_schema(DomainRecordSchema::new(kind(0), DomainRecordClass::Record))?;
        let mut system = BoundarySystemContract::new(
            "unread-change-read",
            BoundaryPhase::StrategicAggregation,
            SystemCadence::Daily,
        );
        system.record_change_reads = vec![kind(0)];
        registrar.register_boundary_system(system, |_, _| Ok(BoundaryProposal::default()))
    }
}

pub(super) fn new_run(window: u32) -> Simulation {
    new_run_with(window, &[&ALL_WATCHED])
}

fn new_run_with(window: u32, plugins: &[&dyn SimulationPlugin]) -> Simulation {
    let (scenario, ids) = demo_scenario();
    let configuration = RunConfiguration::play_as_character(
        "seat.commander",
        "controller.human",
        ids.commander,
        "permission.military-command",
    )
    .with_record_change_window(window);
    let manifest = manifest_for_configuration(&scenario, &configuration);
    Simulation::new_with_run_configuration_and_plugins(
        129,
        scenario,
        manifest,
        configuration,
        plugins,
    )
    .expect("the record change fixture should load")
}

/// The request of boundary `boundary`, one a day from the epoch.
fn request(boundary: u64) -> BoundaryRequest {
    let day = i64::try_from(boundary - 1).expect("fixture days fit");
    BoundaryRequest::at(SimTime::from_minutes(day * 1_440)).with_cadence(SystemCadence::Daily)
}

pub(super) fn settle_through(simulation: &mut Simulation, last: u64) {
    let first = simulation.latest_boundary_id().map_or(1, |id| id.get() + 1);
    for boundary in first..=last {
        simulation
            .settle_boundary(request(boundary))
            .expect("the fixture boundary should settle");
    }
}

/// Every change of `kind` since `since`, paged `PAGE` at a time.
fn page_all(
    view: &SimulationView<'_>,
    kind: &DomainRecordKind,
    since: BoundaryId,
) -> Vec<DomainRecordChangeEntry> {
    let mut changes = Vec::new();
    let mut after = None;
    loop {
        let page = view
            .domain_record_changes_of_kind(kind, since, after.as_ref(), PAGE)
            .expect("a declared kind within the window should page");
        assert_eq!(page.since, since);
        assert!(page.changes.len() <= PAGE);
        if let Some(next) = page.next {
            assert_eq!(page.changes.len(), PAGE);
            assert_eq!(
                page.changes.last().map(DomainRecordChangeEntry::cursor),
                Some(next)
            );
        }
        changes.extend(page.changes);
        match page.next {
            Some(next) => after = Some(next),
            None => return changes,
        }
    }
}

/// What a reader of every kind is told since `since`: the changed kinds and
/// every kind's changes.
fn answers(
    simulation: &Simulation,
    since: BoundaryId,
) -> (Vec<DomainRecordKind>, Vec<Vec<DomainRecordChangeEntry>>) {
    let reads = read_keys(&all_kinds());
    let view = simulation.plugin_view("fixture-reader", &reads);
    let kinds = view
        .domain_record_kinds_changed(since)
        .expect("a since within the window should answer")
        .kinds;
    let changes = all_kinds()
        .iter()
        .map(|kind| page_all(&view, kind, since))
        .collect();
    (kinds, changes)
}

/// The same answer from a scan of the retained boundary records.
fn scan(
    simulation: &Simulation,
    since: BoundaryId,
) -> (Vec<DomainRecordKind>, Vec<Vec<DomainRecordChangeEntry>>) {
    let changes = all_kinds()
        .iter()
        .map(|kind| {
            simulation
                .boundaries()
                .iter()
                .filter(|boundary| boundary.id > since)
                .flat_map(|boundary| {
                    (0_u64..)
                        .zip(&boundary.record_changes)
                        .filter(|(_, change)| change.current.reference.kind == *kind)
                        .map(|(change_index, change)| DomainRecordChangeEntry {
                            boundary: boundary.id,
                            change_index,
                            record: change.current.reference.clone(),
                            version: change.current.version,
                            change: match change.operation {
                                DomainRecordOperation::Created => DomainRecordChangeKind::Created,
                                DomainRecordOperation::Updated => DomainRecordChangeKind::Updated,
                                DomainRecordOperation::Retired | DomainRecordOperation::Deleted => {
                                    DomainRecordChangeKind::Retired
                                }
                            },
                        })
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let kinds = all_kinds()
        .into_iter()
        .zip(&changes)
        .filter(|(_, changes)| !changes.is_empty())
        .map(|(kind, _)| kind)
        .collect();
    (kinds, changes)
}

#[test]
fn record_change_pages_equal_a_scan_of_the_window_over_ten_thousand_changes() {
    let window = 150;
    let mut simulation = new_run(window);

    // While the window still holds every boundary, the index lists every
    // change since the start.
    settle_through(&mut simulation, 100);
    assert_eq!(
        answers(&simulation, BoundaryId::new(0)),
        scan(&simulation, BoundaryId::new(0))
    );

    // 200 boundaries of 50 changes: 10,000 changes over 50 kinds, every
    // operation among them.
    settle_through(&mut simulation, 200);
    let changes = simulation
        .boundaries()
        .iter()
        .flat_map(|boundary| &boundary.record_changes)
        .collect::<Vec<_>>();
    assert_eq!(changes.len(), 10_000);
    let kinds = changes
        .iter()
        .map(|change| &change.current.reference.kind)
        .collect::<BTreeSet<_>>();
    assert_eq!(kinds.len(), 50);
    for operation in [
        DomainRecordOperation::Created,
        DomainRecordOperation::Updated,
        DomainRecordOperation::Retired,
        DomainRecordOperation::Deleted,
    ] {
        assert!(changes.iter().any(|change| change.operation == operation));
    }

    // Every since the window covers answers exactly the scan, the oldest
    // (latest minus the window) included.
    for since in [50, 51, 120, 199] {
        let since = BoundaryId::new(since);
        let (kinds, changes) = answers(&simulation, since);
        assert_eq!((kinds.clone(), changes.clone()), scan(&simulation, since));
        if since.get() == 50 {
            assert_eq!(changes.iter().map(Vec::len).sum::<usize>(), 7_500);
            assert!(!kinds.contains(&kind(QUIET_KIND)));
        }
    }

    // The latest boundary itself: nothing after it.
    let latest = BoundaryId::new(200);
    let (kinds, changes) = answers(&simulation, latest);
    assert!(kinds.is_empty());
    assert!(changes.iter().all(Vec::is_empty));

    // A kind with no change in the window has no index entry at all, so its
    // read visits nothing; a kind whose last change is at or before the
    // lower bound answers from its head without walking; an active kind's
    // walk visits the entries it lists plus the one that tells it more
    // follow. The visit count is taken at the walk itself.
    let index = &simulation.state.scheduler.record_changes;
    assert!(!index.holds_kind(&kind(QUIET_KIND)));
    assert!(index.holds_kind(&kind(0)));
    let (page, more, visited) =
        index.changes_of_kind_after(&kind(QUIET_KIND), (BoundaryId::new(50), u64::MAX), PAGE);
    assert!(page.is_empty() && !more);
    assert_eq!(visited, 0);
    let (page, more, visited) =
        index.changes_of_kind_after(&kind(0), (BoundaryId::new(200), u64::MAX), PAGE);
    assert!(page.is_empty() && !more);
    assert_eq!(visited, 0);
    let (page, more, visited) =
        index.changes_of_kind_after(&kind(0), (BoundaryId::new(50), u64::MAX), PAGE);
    assert_eq!(page.len(), PAGE);
    assert!(more);
    assert_eq!(visited, PAGE + 1);
    let last = page.last().expect("a full page").cursor();
    let (rest, more, visited) =
        index.changes_of_kind_after(&kind(0), (last.boundary, last.change_index), usize::MAX - 1);
    assert!(!rest.is_empty() && !more);
    assert_eq!(visited, rest.len());

    // A kind the reader did not declare is refused; the changed kinds list
    // only the declared ones.
    let declared = (0..25).map(kind).collect::<Vec<_>>();
    let reads = read_keys(&declared);
    let view = simulation.plugin_view("fixture-reader", &reads);
    let error = view
        .domain_record_changes_of_kind(&kind(30), BoundaryId::new(150), None, PAGE)
        .expect_err("an undeclared kind is refused");
    assert_eq!(error.code, ErrorCode::UndeclaredStateRead);
    let listed = view
        .domain_record_kinds_changed(BoundaryId::new(150))
        .expect("a declared reader lists its kinds");
    assert_eq!(listed.through, BoundaryId::new(200));
    let listed = listed.kinds;
    assert!(!listed.is_empty());
    assert!(listed.iter().all(|kind| declared.contains(kind)));

    // A since older than the window fails closed with its own code, never a
    // partial page; one after the latest boundary is out of range.
    for since in [0, 49] {
        let error = view
            .domain_record_changes_of_kind(&kind(0), BoundaryId::new(since), None, PAGE)
            .expect_err("a since older than the window is refused");
        assert_eq!(error.code, ErrorCode::RecordChangeWindowExceeded);
        let error = view
            .domain_record_kinds_changed(BoundaryId::new(since))
            .expect_err("a since older than the window is refused");
        assert_eq!(error.code, ErrorCode::RecordChangeWindowExceeded);
    }
    let error = view
        .domain_record_changes_of_kind(&kind(0), BoundaryId::new(201), None, PAGE)
        .expect_err("a since after the latest boundary is refused");
    assert_eq!(error.code, ErrorCode::ValueOutOfRange);
}

#[test]
fn record_changes_are_identical_after_seal_continuation_restore_snapshot_and_fork() {
    let window = 30;
    let mut live = new_run(window);
    settle_through(&mut live, 60);
    let since = BoundaryId::new(30);
    let expected = answers(&live, since);
    assert_eq!(expected, scan(&live, since));

    // A fork shares the index.
    let fork = live.fork();
    assert_eq!(answers(&fork, since), expected);

    // A seal removes the boundary records but not the index.
    let mut sealed = live
        .fork()
        .into_compacted()
        .expect("the fixture should compact");
    sealed
        .seal_evidence()
        .expect("the evidence should seal")
        .expect("there is evidence to seal");
    assert!(sealed.runtime().boundaries().len() < live.boundaries().len());
    assert_eq!(answers(sealed.runtime(), since), expected);

    // A continuation checkpoint of the sealed run carries the index through
    // JSON, and its restore answers the same.
    let (checkpoint, hash) = sealed
        .continuation_checkpoint()
        .expect("the sealed run writes a continuation checkpoint");
    assert_eq!(
        checkpoint.record_changes,
        live.state.scheduler.record_changes.entries()
    );
    let json = checkpoint.to_json().expect("the checkpoint serializes");
    let mut restored = CompactedSimulation::from_continuation_checkpoint_json_verified(
        &json,
        &hash,
        &[&ALL_WATCHED],
    )
    .expect("the continuation checkpoint restores");
    assert_eq!(answers(restored.runtime(), since), expected);

    // A snapshot restore rebuilds the index from the journal.
    let mut from_snapshot =
        Simulation::from_snapshot_with_plugins(live.snapshot(), &[&ALL_WATCHED])
            .expect("the snapshot restores");
    assert_eq!(answers(&from_snapshot, since), expected);

    // Each keeps the same index as the run goes on and old boundaries
    // leave the window.
    settle_through(&mut live, 75);
    settle_through(&mut from_snapshot, 75);
    for boundary in 61..=75 {
        restored
            .settle_boundary(request(boundary))
            .expect("the restored run settles");
    }
    let since = BoundaryId::new(45);
    let expected = answers(&live, since);
    assert_eq!(expected, scan(&live, since));
    assert_eq!(answers(&from_snapshot, since), expected);
    assert_eq!(answers(restored.runtime(), since), expected);
    assert_eq!(
        restored.runtime().state.scheduler.record_changes.entries(),
        live.state.scheduler.record_changes.entries()
    );

    // A checkpoint whose index disagrees with the record store, or holds a
    // change outside the window, is refused even with its hash recomputed.
    let refuse = |label: &str, tamper: &dyn Fn(&mut Vec<DomainRecordChangeEntry>)| {
        let mut tampered = checkpoint.clone();
        tamper(&mut tampered.record_changes);
        tampered.continuation_hash = tampered
            .compute_continuation_hash()
            .expect("the tampered checkpoint hashes");
        let error = CompactedSimulation::from_continuation_checkpoint_with_plugins(
            tampered,
            &[&ALL_WATCHED],
        )
        .err()
        .unwrap_or_else(|| panic!("{label} must be refused"));
        assert_eq!(error.code, ErrorCode::InvalidSnapshot, "{label}");
    };
    refuse("a version the store does not hold", &|changes| {
        changes
            .last_mut()
            .expect("the window holds changes")
            .version += 1;
    });
    refuse("a change before the window", &|changes| {
        changes
            .first_mut()
            .expect("the window holds changes")
            .boundary = BoundaryId::new(30);
    });
    refuse("a record's latest change left out", &|changes| {
        changes.pop();
    });
    refuse("a repeated change", &|changes| {
        let last = changes.last().expect("the window holds changes").clone();
        changes.push(last);
    });
    refuse("the latest change moved to another position", &|changes| {
        changes
            .last_mut()
            .expect("the window holds changes")
            .change_index += 1_000;
    });
    refuse("one change under two kinds", &|changes| {
        let mut twin = changes.last().expect("the window holds changes").clone();
        twin.record.kind = if twin.record.kind == kind(0) {
            kind(1)
        } else {
            kind(0)
        };
        changes.push(twin);
    });
    refuse("a record created again", &|changes| {
        let first = changes.first().expect("the window holds changes").clone();
        let last = changes.last().expect("the window holds changes").cursor();
        changes.push(DomainRecordChangeEntry {
            boundary: last.boundary,
            change_index: last.change_index + 1_000,
            version: 1,
            change: DomainRecordChangeKind::Created,
            ..first
        });
    });
    refuse("the right version but another kind of change", &|changes| {
        let last = changes.last_mut().expect("the window holds changes");
        last.change = match last.change {
            DomainRecordChangeKind::Created | DomainRecordChangeKind::Updated => {
                DomainRecordChangeKind::Retired
            }
            DomainRecordChangeKind::Retired => DomainRecordChangeKind::Updated,
        };
    });
}

#[test]
fn a_run_without_a_window_keeps_no_index_and_writes_no_record_changes() {
    let mut simulation = new_run(0);
    settle_through(&mut simulation, 3);
    assert!(
        simulation
            .state
            .scheduler
            .record_changes
            .entries()
            .is_empty()
    );
    let reads = read_keys(&all_kinds());
    let view = simulation.plugin_view("fixture-reader", &reads);
    let error = view
        .domain_record_changes_of_kind(&kind(0), BoundaryId::new(2), None, PAGE)
        .expect_err("a run without a window answers nothing before its latest boundary");
    assert_eq!(error.code, ErrorCode::RecordChangeWindowExceeded);
    let page = view
        .domain_record_changes_of_kind(&kind(0), BoundaryId::new(3), None, PAGE)
        .expect("the latest boundary answers");
    assert!(page.changes.is_empty() && page.next.is_none());
    assert_eq!(page.through, BoundaryId::new(3));
    let (checkpoint, _) = simulation
        .into_compacted()
        .expect("the fixture should compact")
        .continuation_checkpoint()
        .expect("the run writes a continuation checkpoint");
    let wire: Value =
        serde_json::from_str(&checkpoint.to_json().expect("the checkpoint serializes"))
            .expect("the checkpoint is JSON");
    assert!(wire.get("record_changes").is_none());
}

#[test]
fn a_boundary_system_reads_the_window_edge_and_never_its_own_boundary() {
    // The reader system checks, inside each boundary, that the oldest since
    // the window covers answers, one older is refused, and its pages hold the
    // last settled boundary and nothing of its own; a failed check fails the
    // boundary, and so this settle.
    let last = 3 * u64::from(READER_WINDOW) + 3;
    let mut simulation = new_run_with(READER_WINDOW, &[&WITH_READER]);
    settle_through(&mut simulation, last);
    assert_eq!(simulation.latest_boundary_id(), Some(BoundaryId::new(last)));
}

#[test]
fn only_kinds_a_system_declares_a_change_read_of_are_indexed() {
    let window = 30;
    let mut simulation = new_run_with(window, &[&HALF_WATCHED]);
    settle_through(&mut simulation, 60);

    // An undeclared kind's changes cost no index entry; the declared kinds
    // are all indexed.
    let index = &simulation.state.scheduler.record_changes;
    let entries = index.entries();
    assert!(!entries.is_empty());
    assert!(entries.iter().all(|entry| entry.record.kind < kind(25)));
    assert!((25..KINDS).all(|unwatched| !index.holds_kind(&kind(unwatched))));
    assert!((0..25).all(|watched| index.holds_kind(&kind(watched))));

    // A declared kind reads as before: exactly the scan.
    let since = BoundaryId::new(30);
    let reads = read_keys(&all_kinds());
    let view = simulation.plugin_view("fixture-reader", &reads);
    let (scan_kinds, scan_changes) = scan(&simulation, since);
    for (watched, expected) in scan_changes.iter().enumerate().take(25) {
        let watched = u64::try_from(watched).expect("fixture kinds fit");
        assert_eq!(&page_all(&view, &kind(watched), since), expected);
    }
    let listed = view
        .domain_record_kinds_changed(since)
        .expect("a since within the window answers");
    assert_eq!(
        listed.kinds,
        scan_kinds
            .into_iter()
            .filter(|changed| *changed < kind(25))
            .collect::<Vec<_>>()
    );

    // Both reads refuse an undeclared kind, even to a reader of its state:
    // the page is refused, the changed kinds leave it out.
    let error = view
        .domain_record_changes_of_kind(&kind(30), since, None, PAGE)
        .expect_err("a kind no system declares a change read of is refused");
    assert_eq!(error.code, ErrorCode::UndeclaredStateRead);
    assert!(!listed.kinds.contains(&kind(30)));

    // The set comes from the persisted descriptors: a snapshot restore and a
    // continuation restore keep the same index.
    let restored = Simulation::from_snapshot_with_plugins(simulation.snapshot(), &[&HALF_WATCHED])
        .expect("the snapshot restores");
    assert_eq!(restored.state.scheduler.record_changes.entries(), entries);
    let (checkpoint, hash) = simulation
        .fork()
        .into_compacted()
        .expect("the fixture should compact")
        .continuation_checkpoint()
        .expect("the run writes a continuation checkpoint");
    let continued = CompactedSimulation::from_continuation_checkpoint_json_verified(
        &checkpoint.to_json().expect("the checkpoint serializes"),
        &hash,
        &[&HALF_WATCHED],
    )
    .expect("the continuation checkpoint restores");
    assert_eq!(
        continued.runtime().state.scheduler.record_changes.entries(),
        entries
    );

    // A change read needs the kind's state-key read.
    let (scenario, ids) = demo_scenario();
    let configuration = RunConfiguration::play_as_character(
        "seat.commander",
        "controller.human",
        ids.commander,
        "permission.military-command",
    )
    .with_record_change_window(window);
    let manifest = manifest_for_configuration(&scenario, &configuration);
    let error = Simulation::new_with_run_configuration_and_plugins(
        129,
        scenario,
        manifest,
        configuration,
        &[&UnreadChangeReadPlugin],
    )
    .err()
    .expect("a change read without its state-key read is refused");
    assert_eq!(error.code, ErrorCode::InvalidPluginRegistration);
}

#[test]
fn a_boundary_system_reads_only_the_changes_it_declares_itself() {
    // One plugin indexes every kind; a second plugin's system reads every
    // kind's state but declares a change read of kind 1 only. Inside each
    // boundary it is refused kind 0's changes, reads kind 1's, and is told
    // only of kind 1; a failed check fails the boundary, and so this settle.
    let mut simulation = new_run_with(10, &[&ALL_WATCHED, &BystanderPlugin]);
    settle_through(&mut simulation, 12);
    assert_eq!(simulation.latest_boundary_id(), Some(BoundaryId::new(12)));

    // A reader that is not a boundary system keeps the wider rule: any kind
    // some boundary system declares.
    let reads = read_keys(&all_kinds());
    let view = simulation.plugin_view("fixture-reader", &reads);
    assert!(
        !view
            .domain_record_changes_of_kind(&kind(0), BoundaryId::new(10), None, PAGE)
            .expect("a host-side reader pages an indexed kind")
            .changes
            .is_empty()
    );
}

/// The watermarked kind of the G-137 merge fixture.
fn watermarked_kind() -> DomainRecordKind {
    DomainRecordKind::new("fixture.changes-watermark", "w")
}

fn watermarked_state() -> StateKey {
    records::record_state_key(&watermarked_kind())
}

fn watermarked_ref(n: u64) -> DomainRecordRef {
    DomainRecordRef {
        kind: watermarked_kind(),
        id: format!("{n:04}"),
    }
}

/// At boundary `b`: creates entry `b` and retires entry `b - 1`.
fn create_and_retire_watermarked(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let boundary = context.boundary_id.get();
    let mut directives = vec![BoundaryDirective::MutateRecord {
        mutation: DomainRecordMutation::Create {
            record: DomainRecordDraft::new(
                watermarked_ref(boundary),
                serde_json::json!({ "boundary": boundary }),
            ),
        },
        summary: "Create the next entry".to_owned(),
    }];
    if boundary >= 2 {
        directives.push(BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Retire {
                record: watermarked_ref(boundary - 1),
                expected_version: 1,
                successor: None,
            },
            summary: "Retire the previous entry".to_owned(),
        });
    }
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

/// At boundary `b >= 3`: deletes entry `b - 2`, retired the boundary before.
fn sweep_watermarked(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let boundary = context.boundary_id.get();
    if boundary < 3 {
        return Ok(BoundaryProposal::default());
    }
    Ok(BoundaryProposal {
        directives: vec![BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Delete {
                record: watermarked_ref(boundary - 2),
                expected_version: 2,
            },
            summary: "Delete a retired entry".to_owned(),
        }],
        ..BoundaryProposal::default()
    })
}

/// G-137 merge (review g137-r3): a watermarked kind created in phase 7 (the
/// creator declares `creates` and a change read of the kind) and swept in
/// phase 12, so the change index holds records whose markers the sweep
/// dropped.
struct WatermarkedChangesPlugin;

impl SimulationPlugin for WatermarkedChangesPlugin {
    fn name(&self) -> &'static str {
        "fixture-record-changes-watermark"
    }

    test_plugin_identity!("00000000000000000000000000000000000000000000000000000000000137c9");

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::new(watermarked_kind(), DomainRecordClass::Record);
        schema.identity_reuse = DomainRecordIdentityReuse::Watermarked;
        registrar.register_record_schema(schema)?;
        let state = watermarked_state();
        let mut creator = BoundarySystemContract::new(
            "a-create",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        creator.reads = vec![state.clone()];
        creator.writes = vec![state.clone()];
        creator.creates = vec![state.clone()];
        creator.record_change_reads = vec![watermarked_kind()];
        creator.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(creator, create_and_retire_watermarked)?;
        let mut sweeper = BoundarySystemContract::new(
            "c-sweep",
            BoundaryPhase::StrategicAggregation,
            SystemCadence::Daily,
        );
        sweeper.reads = vec![state.clone()];
        sweeper.writes = vec![state];
        sweeper.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(sweeper, sweep_watermarked)
    }
}

/// G-129 x G-137: records whose deletion markers a watermarked kind dropped
/// keep their in-window change entries, a continuation restore accepts them,
/// and a tamper that only the watermark or the deletion rule catches is
/// refused.
#[test]
fn a_watermarked_kind_keeps_the_changes_of_records_whose_markers_it_dropped() {
    let mut simulation = new_run_with(4, &[&WatermarkedChangesPlugin]);
    settle_through(&mut simulation, 10);

    // Entries 1-8 were deleted and their markers dropped; 9 is retired and
    // 10 active.
    for n in 1..=10 {
        assert_eq!(
            simulation
                .state
                .current
                .domain_records
                .get(&watermarked_ref(n))
                .is_some(),
            n >= 9,
            "entry {n:04}"
        );
    }

    // The window is boundaries 7-10.
    let entries = simulation.state.scheduler.record_changes.entries();
    let shape = |n: u64| {
        entries
            .iter()
            .filter(|entry| entry.record == watermarked_ref(n))
            .map(|entry| entry.change)
            .collect::<Vec<_>>()
    };
    let (created, retired) = (
        DomainRecordChangeKind::Created,
        DomainRecordChangeKind::Retired,
    );
    assert_eq!(shape(5), [retired]);
    assert_eq!(shape(6), [retired, retired]);
    assert_eq!(shape(7), [created, retired, retired]);
    assert_eq!(shape(8), [created, retired, retired]);
    assert_eq!(shape(9), [created, retired]);
    assert_eq!(shape(10), [created]);

    let page = |simulation: &Simulation| {
        let reads = [watermarked_state()];
        let view = simulation.plugin_view("fixture-reader", &reads);
        let page = view
            .domain_record_changes_of_kind(&watermarked_kind(), BoundaryId::new(6), None, PAGE)
            .expect("the watermarked kind pages its window");
        (page.through, page.changes, page.next)
    };

    let (checkpoint, _) = simulation
        .continuation_checkpoint()
        .expect("the run writes a continuation checkpoint");
    let restored = CompactedSimulation::from_continuation_checkpoint_with_plugins(
        checkpoint.clone(),
        &[&WatermarkedChangesPlugin],
    )
    .expect("dropped markers with in-window changes restore");
    assert_eq!(
        restored.runtime().state.scheduler.record_changes.entries(),
        entries
    );
    assert_eq!(page(restored.runtime()), page(&simulation));

    let refuse = |label: &str, tamper: &dyn Fn(&mut Vec<DomainRecordChangeEntry>)| {
        let mut tampered = checkpoint.clone();
        tamper(&mut tampered.record_changes);
        tampered.continuation_hash = tampered
            .compute_continuation_hash()
            .expect("the tampered checkpoint hashes");
        let error = CompactedSimulation::from_continuation_checkpoint_with_plugins(
            tampered,
            &[&WatermarkedChangesPlugin],
        )
        .err()
        .unwrap_or_else(|| panic!("{label} must be refused"));
        assert_eq!(error.code, ErrorCode::InvalidSnapshot, "{label}");
    };
    // Above the greatest id: only the watermark condition catches it.
    refuse("a dropped record renamed above the watermark", &|changes| {
        for change in changes
            .iter_mut()
            .filter(|change| change.record == watermarked_ref(7))
        {
            change.record = watermarked_ref(9999);
        }
    });
    // `[Created, Retired]`: only `deletion || count == 1` catches it.
    refuse("a dropped record's deletion left out", &|changes| {
        let deletion = changes
            .iter()
            .rposition(|change| change.record == watermarked_ref(7))
            .expect("entry 0007 is in the window");
        changes.remove(deletion);
    });
}
