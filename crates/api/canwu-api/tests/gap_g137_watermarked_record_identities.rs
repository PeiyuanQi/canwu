//! A record kind that mints its identities in order keeps no deleted-record
//! marker below its watermark (downstream gap G-137).
//!
//! The fixture keeps two record kinds with the same lifecycle: every
//! boundary creates the next entry, retires the one before it, and deletes
//! the one before that; later boundaries delete the newest entry and then
//! create past it. The `ledger` kind declares
//! `DomainRecordIdentityReuse::Watermarked`; the `plain` kind does not. A
//! knowledge record names the first ledger entry, which is later dropped.
//!
//! An unsealed run, a run that releases its evidence, and a run restored
//! from the releasing run's continuation checkpoint after a release take the
//! same inputs and must agree on every checkpoint hash and state hash: the
//! markers leave in the boundary commit, not at a release. The ledger holds
//! at most one marker, its watermark's, the plain kind keeps every marker,
//! and an ID at or below the watermark is refused on every run.

#![allow(clippy::too_many_lines, clippy::unnecessary_wraps)]

use canwu_api::{
    BoundaryContext, BoundaryDirective, BoundaryPhase, BoundaryProposal, BoundaryRequest,
    BoundarySystemContract, BoundarySystemHandler, Canwu, CanwuError, CompactedCanwu, DomainRecord,
    DomainRecordClass, DomainRecordDraft, DomainRecordIdentityReuse, DomainRecordKind,
    DomainRecordMutation, DomainRecordRef, DomainRecordSchema, EntityRef, ErrorCode,
    KnowledgeHolderRef, KnowledgeOrigin, KnowledgeRecordDraft, KnowledgeRecordKind,
    KnowledgeSchemaId, KnowledgeSubject, KnowledgeSubjectSchema, KnowledgeSubjectTarget,
    KnowledgeSubjectTargetKind, KnowledgeWriteGrant, PayloadSchema, PersonId,
    PluginKnowledgeSchema, PluginRegistrar, Scenario, SimDuration, SimTime, SimulationPlugin,
    SimulationView, StateKey, StateVisibility, SystemCadence,
};
use serde_json::json;

const PLUGIN: &str = "fixture-watermark";
/// The boundary that mints an ID the ledger has released, and a fresh one.
const MINT: u64 = 12;
const DAYS: i64 = 14;

fn ledger_kind() -> DomainRecordKind {
    DomainRecordKind::new(PLUGIN, "ledger")
}

fn plain_kind() -> DomainRecordKind {
    DomainRecordKind::new(PLUGIN, "plain")
}

/// The IDs of both kinds come from one counter of fixed width, so their
/// string order is their minting order.
fn entry(kind: DomainRecordKind, n: u64) -> DomainRecordRef {
    DomainRecordRef {
        kind,
        id: format!("{n:04}"),
    }
}

fn record_state(kind: DomainRecordKind) -> StateKey {
    DomainRecordSchema::new(kind, DomainRecordClass::Record).state_key()
}

fn knowledge_schema() -> KnowledgeSchemaId {
    KnowledgeSchemaId::new(KnowledgeRecordKind::new("fixture.watermark", "note"), 1)
}

const fn knowledge_holder() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(1))
}

fn about_first_entry() -> KnowledgeSubject {
    KnowledgeSubject {
        role: "about".to_owned(),
        target: KnowledgeSubjectTarget::DomainRecord(entry(ledger_kind(), 1)),
    }
}

fn day(day: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::days(day)
}

fn mutate(mutation: DomainRecordMutation, summary: &str) -> BoundaryDirective {
    BoundaryDirective::MutateRecord {
        mutation,
        summary: summary.to_owned(),
    }
}

/// The shared lifecycle of entry `n` of `kind` at boundary `b`.
fn lifecycle(kind: &DomainRecordKind, b: u64) -> Vec<BoundaryDirective> {
    let create = |n| {
        mutate(
            DomainRecordMutation::Create {
                record: DomainRecordDraft::new(entry(kind.clone(), n), json!({ "n": n })),
            },
            "Create the next entry",
        )
    };
    let retire = |n| {
        mutate(
            DomainRecordMutation::Retire {
                record: entry(kind.clone(), n),
                expected_version: 1,
                successor: None,
            },
            "Retire an entry",
        )
    };
    let delete = |n| {
        mutate(
            DomainRecordMutation::Delete {
                record: entry(kind.clone(), n),
                expected_version: 2,
            },
            "Delete a retired entry",
        )
    };
    match b {
        1 => vec![create(1)],
        2 => vec![create(2), retire(1)],
        3..=8 => vec![create(b), retire(b - 1), delete(b - 2)],
        // The newest entry retires, then is deleted while it is the
        // greatest identity, so its marker is the watermark's.
        9 => vec![retire(8), delete(7)],
        10 => vec![delete(8)],
        // A create past a deleted greatest identity drops its marker.
        11 => vec![create(9)],
        _ => Vec::new(),
    }
}

/// What a system that mints from a host's input does: an ID at or below the
/// ledger's watermark, or an existing plain record, is its own recorded
/// refusal, never a failed boundary.
fn mint(
    view: &SimulationView<'_>,
    kind: &DomainRecordKind,
    n: u64,
) -> Result<BoundaryDirective, CanwuError> {
    let reference = entry(kind.clone(), n);
    let taken = view.domain_record(&reference)?.is_some()
        || view
            .domain_record_watermark(kind)?
            .is_some_and(|watermark| kind == &ledger_kind() && reference.id <= watermark.id);
    Ok(if taken {
        BoundaryDirective::Emit {
            event_type: "mint_refused".to_owned(),
            summary: format!("refused {reference}"),
            affected: Vec::new(),
        }
    } else {
        mutate(
            DomainRecordMutation::Create {
                record: DomainRecordDraft::new(reference, json!({ "n": n })),
            },
            "Mint a host-chosen entry",
        )
    })
}

/// How boundary `MINT` treats an ID the ledger has released.
#[derive(Clone, Copy)]
enum Minting {
    /// Checks first, as a plugin should.
    Checked,
    /// Proposes the ledger create anyway.
    ForcedLedger,
    /// Proposes the plain create anyway.
    ForcedPlain,
    /// At boundary `BELOW_MARKER`, when the ledger holds only the marker of
    /// its greatest identity, proposes a create below it.
    ForcedBelowMarker,
}

/// The boundary at which the ledger's only record is its watermark's marker
/// (entry 8, deleted at boundary 10).
const BELOW_MARKER: u64 = 11;

fn propose(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
    minting: Minting,
) -> Result<BoundaryProposal, CanwuError> {
    let b = context.boundary_id.get();
    let mut directives = lifecycle(&ledger_kind(), b);
    directives.extend(lifecycle(&plain_kind(), b));
    if b == MINT {
        let released = |kind| {
            mutate(
                DomainRecordMutation::Create {
                    record: DomainRecordDraft::new(entry(kind, 3), json!({ "n": 3 })),
                },
                "Mint a released entry",
            )
        };
        match minting {
            Minting::Checked => {
                for kind in [ledger_kind(), plain_kind()] {
                    directives.push(mint(view, &kind, 3)?);
                }
                directives.push(mint(view, &ledger_kind(), 10)?);
            }
            Minting::ForcedLedger => directives.push(released(ledger_kind())),
            Minting::ForcedPlain => directives.push(released(plain_kind())),
            Minting::ForcedBelowMarker => {}
        }
    }
    if b == BELOW_MARKER && matches!(minting, Minting::ForcedBelowMarker) {
        directives.push(mutate(
            DomainRecordMutation::Create {
                record: DomainRecordDraft::new(entry(ledger_kind(), 5), json!({ "n": 5 })),
            },
            "Mint below a marker-held watermark",
        ));
    }
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

fn checked(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    propose(view, context, Minting::Checked)
}

fn forced_ledger(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    propose(view, context, Minting::ForcedLedger)
}

fn forced_plain(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    propose(view, context, Minting::ForcedPlain)
}

fn forced_below_marker(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    propose(view, context, Minting::ForcedBelowMarker)
}

/// Publishes, once, a note about the first ledger entry while it exists.
fn note(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    if context.boundary_id.get() != 2 {
        return Ok(BoundaryProposal::default());
    }
    Ok(BoundaryProposal {
        directives: vec![BoundaryDirective::PublishKnowledge {
            visibility: StateVisibility::SameBoundary,
            producer_correlation: None,
            supersession: canwu_api::KnowledgeSupersession::Explicit,
            groups: vec![canwu_api::KnowledgePublicationGroup {
                holders: vec![knowledge_holder()],
                records: vec![KnowledgeRecordDraft {
                    schema: knowledge_schema(),
                    subjects: vec![about_first_entry()],
                    payload: json!({ "seen": 1 }),
                    as_of: Some(context.at),
                    confidence_per_mille: 1_000,
                    origin: KnowledgeOrigin {
                        method: "fixture.watermark".to_owned(),
                        evidence: Vec::new(),
                    },
                    supersedes: Vec::new(),
                    contradicts: Vec::new(),
                }],
            }],
            summary: "A note about the first ledger entry".to_owned(),
        }],
        ..BoundaryProposal::default()
    })
}

fn register(
    registrar: &mut PluginRegistrar<'_>,
    handler: BoundarySystemHandler,
) -> Result<(), CanwuError> {
    let mut ledger = DomainRecordSchema::new(ledger_kind(), DomainRecordClass::Record);
    ledger.identity_reuse = DomainRecordIdentityReuse::Watermarked;
    registrar.register_record_schema(ledger)?;
    registrar.register_record_schema(DomainRecordSchema::new(
        plain_kind(),
        DomainRecordClass::Record,
    ))?;
    registrar.register_knowledge_schema(PluginKnowledgeSchema {
        id: knowledge_schema(),
        schema_hash: "00000000000000000000000000000000000000000000000000000000000137c2".to_owned(),
        writable: true,
        payload_schema: PayloadSchema::Any,
        subjects: vec![KnowledgeSubjectSchema {
            role: "about".to_owned(),
            targets: vec![KnowledgeSubjectTargetKind::Domain(ledger_kind())],
            required: true,
            multiple: false,
        }],
        retention: canwu_api::KnowledgeRetention::Keep,
    })?;
    let states = vec![record_state(ledger_kind()), record_state(plain_kind())];
    let mut entries = BoundarySystemContract::new(
        "a-entries",
        BoundaryPhase::DomainDeltaProposal,
        SystemCadence::Daily,
    );
    entries.reads.clone_from(&states);
    entries.writes = states;
    // A watermarked kind's creates are declared; the plain kind's need not be.
    entries.creates = vec![record_state(ledger_kind())];
    entries.emits = vec!["mint_refused".to_owned()];
    entries.visibility = StateVisibility::SameBoundary;
    registrar.register_boundary_system(entries, handler)?;

    let mut noting = BoundarySystemContract::new(
        "b-note",
        BoundaryPhase::PerspectiveAndReportMaterialization,
        SystemCadence::Daily,
    );
    noting.reads = vec![StateKey::core_knowledge(), record_state(ledger_kind())];
    noting.knowledge_writes = vec![KnowledgeWriteGrant {
        schema: knowledge_schema(),
        visibilities: vec![StateVisibility::SameBoundary],
    }];
    registrar.register_boundary_system(noting, note)
}

struct Fixture(Minting);

impl SimulationPlugin for Fixture {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000137c1"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        register(
            registrar,
            match self.0 {
                Minting::Checked => checked,
                Minting::ForcedLedger => forced_ledger,
                Minting::ForcedPlain => forced_plain,
                Minting::ForcedBelowMarker => forced_below_marker,
            },
        )
    }
}

static CHECKED: Fixture = Fixture(Minting::Checked);
static FORCED_LEDGER: Fixture = Fixture(Minting::ForcedLedger);
static FORCED_PLAIN: Fixture = Fixture(Minting::ForcedPlain);
static FORCED_BELOW_MARKER: Fixture = Fixture(Minting::ForcedBelowMarker);

fn scenario() -> Scenario {
    Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
}

fn settle(day_number: i64) -> BoundaryRequest {
    BoundaryRequest::at(day(day_number)).with_cadence(SystemCadence::Daily)
}

/// The records of one kind a run holds, and how many of them are markers.
fn held(records: impl Iterator<Item = DomainRecord>) -> (Vec<String>, usize) {
    let records: Vec<_> = records.collect();
    let markers = records.iter().filter(|record| record.is_deleted()).count();
    (
        records
            .into_iter()
            .map(|record| record.reference.id)
            .collect(),
        markers,
    )
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

/// G-137's acceptance: the markers of the watermarked kind below its
/// watermark are gone, after a release as before it; a create with a
/// released ID is still refused, on a run restored after the release too;
/// the kind that did not opt in keeps every marker exactly as before; and an
/// unsealed run, a releasing run, and a restored run hold the same state at
/// every boundary.
#[test]
fn watermarked_markers_leave_and_released_ids_stay_refused() {
    let plugins: [&dyn SimulationPlugin; 1] = [&CHECKED];
    let mut unsealed = Canwu::new_with_plugins(137, scenario(), &plugins).expect("fixture starts");
    let mut released = unsealed.fork().into_compacted().expect("a compact copy");
    let mut restored: Option<CompactedCanwu> = None;
    // The deleted version of entry 8, the watermark's marker, which the
    // create at day 11 drops.
    let mut watermark_marker = None;

    for d in 1..=DAYS {
        unsealed
            .settle_boundary(settle(d))
            .expect("boundary settles");
        released
            .settle_boundary(settle(d))
            .expect("boundary settles");
        if let Some(run) = &mut restored {
            run.settle_boundary(settle(d)).expect("boundary settles");
        }

        let expected = (
            unsealed.checkpoint_hash().to_owned(),
            unsealed.authoritative_state_hash().expect("state hash"),
        );
        let compact_runs = std::iter::once(&released).chain(restored.as_ref());
        for run in compact_runs {
            assert_eq!(
                (
                    run.checkpoint_hash().to_owned(),
                    run.authoritative_state_hash().expect("state hash"),
                ),
                expected,
                "a release or a restore changes no state at day {d}"
            );
        }

        let ledger = held(unsealed.domain_records_of_kind(&ledger_kind()).cloned());
        let plain = held(unsealed.domain_records_of_kind(&plain_kind()).cloned());
        assert!(
            ledger.1 <= 1,
            "the ledger keeps one marker at most, day {d}"
        );
        let b = d.unsigned_abs();
        match b {
            // Created, retired, and deleted entries alike: every plain
            // marker stays; the ledger keeps only its two newest entries.
            3..=8 => {
                assert_eq!(plain.0.len(), usize::try_from(b).expect("small"));
                assert_eq!(plain.1, usize::try_from(b - 2).expect("small"));
                assert_eq!(ledger.0, vec![format!("{:04}", b - 1), format!("{b:04}")]);
                assert_eq!(ledger.1, 0);
            }
            // The greatest identity's marker is the watermark's.
            10 => {
                assert_eq!(ledger, (ids(&["0008"]), 1));
                assert_eq!((plain.0.len(), plain.1), (8, 8));
                watermark_marker = unsealed
                    .current_domain_record_version(&entry(ledger_kind(), 8))
                    .expect("a version read");
                assert!(watermark_marker.is_some());
            }
            // A create past it drops it.
            11 => {
                assert_eq!(ledger, (ids(&["0009"]), 0));
                assert_eq!((plain.0.len(), plain.1), (9, 8));
                assert!(unsealed.domain_record(&entry(ledger_kind(), 8)).is_none());
                assert!(
                    unsealed
                        .domain_record(&entry(plain_kind(), 8))
                        .is_some_and(DomainRecord::is_deleted)
                );
                // The dropped marker's version was established at boundary
                // 10, which the releasing run archived at day 10, so the
                // drop pins it: a sealed run answers as an unsealed one.
                let version = watermark_marker.as_ref().expect("kept at day 10");
                let kept = unsealed.kept_domain_record_version(version);
                assert!(kept.is_some(), "the unsealed run keeps the dropped version");
                assert_eq!(released.kept_domain_record_version(version), kept);
            }
            // The released ID is refused, the fresh one is minted.
            MINT => {
                assert_eq!(ledger, (ids(&["0009", "0010"]), 0));
                for run_events in [
                    unsealed.events(),
                    released.events(),
                    restored.as_ref().expect("restored").events(),
                ] {
                    let refused: Vec<_> = run_events
                        .iter()
                        .filter(|event| event.summary.starts_with("refused "))
                        .map(|event| event.summary.clone())
                        .collect();
                    assert_eq!(
                        refused,
                        vec![
                            format!("refused {}", entry(ledger_kind(), 3)),
                            format!("refused {}", entry(plain_kind(), 3)),
                        ]
                    );
                }
            }
            _ => {}
        }

        if d % 4 == 0 || d == 10 {
            released
                .release_evidence()
                .expect("the run releases")
                .expect("something settled");
        }
        if d == 10 {
            let (checkpoint, hash) = released
                .continuation_checkpoint()
                .expect("the continuation checkpoint builds");
            restored = Some(
                CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
                    .expect("a run whose note names a dropped entry restores"),
            );
        }
    }

    // The note still names the dropped entry on every run.
    for heads in [
        unsealed.knowledge_heads(
            &knowledge_holder(),
            &knowledge_schema().kind,
            &[about_first_entry()],
        ),
        restored.as_ref().expect("restored").knowledge_heads(
            &knowledge_holder(),
            &knowledge_schema().kind,
            &[about_first_entry()],
        ),
    ] {
        assert_eq!(heads.expect("a read of the note").records.len(), 1);
    }

    // A full snapshot audits the record history, dropped markers included,
    // by replaying every boundary's changes.
    let saved = unsealed.snapshot_json().expect("the snapshot encodes");
    let reloaded =
        Canwu::from_snapshot_json_with_plugins(&saved, &plugins).expect("the snapshot restores");
    assert_eq!(reloaded.checkpoint_hash(), unsealed.checkpoint_hash());
}

/// Runs the fixture through the boundary before `at`, releasing its evidence
/// after each, then settles `at`, which proposes a forced create: the run
/// must refuse the boundary with `code` and keep its state.
fn forced_create_is_refused(plugin: &'static Fixture, at: u64, code: &ErrorCode) {
    let plugins: [&dyn SimulationPlugin; 1] = [plugin];
    let mut run = Canwu::new_with_plugins(137, scenario(), &plugins)
        .expect("fixture starts")
        .into_compacted()
        .expect("a compact copy");
    for d in 1..i64::try_from(at).expect("small") {
        run.settle_boundary(settle(d)).expect("boundary settles");
        let _ = run.release_evidence().expect("the run releases");
    }
    let before = (
        run.checkpoint_hash().to_owned(),
        run.authoritative_state_hash().expect("state hash"),
    );
    let error = run
        .settle_boundary(settle(i64::try_from(at).expect("small")))
        .expect_err("a create of a used identity is refused");
    assert_eq!(&error.code, code, "{error}");
    assert_eq!(
        (
            run.checkpoint_hash().to_owned(),
            run.authoritative_state_hash().expect("state hash"),
        ),
        before,
        "a refused boundary changes nothing"
    );
}

/// A create below the watermark is refused with its own code, after the
/// marker that once kept the identity is gone; a kind that did not opt in
/// refuses it, as before, because its marker stays.
#[test]
fn a_create_of_a_released_identity_is_refused() {
    forced_create_is_refused(
        &FORCED_LEDGER,
        MINT,
        &ErrorCode::DomainRecordIdentityBelowWatermark,
    );
    forced_create_is_refused(&FORCED_PLAIN, MINT, &ErrorCode::DuplicateDomainRecord);
}

/// The watermark counts a deleted greatest identity: while the ledger holds
/// only the marker of entry 8, a create of entry 5 is refused below it.
#[test]
fn a_create_below_a_watermark_held_by_a_marker_is_refused() {
    forced_create_is_refused(
        &FORCED_BELOW_MARKER,
        BELOW_MARKER,
        &ErrorCode::DomainRecordIdentityBelowWatermark,
    );
}

/// G-137's acceptance on a run that releases its evidence after every
/// boundary (CM Design's named test): after each release the watermarked
/// kind keeps no marker below its watermark, and a create with a released
/// identity is still refused.
#[test]
fn after_a_release_markers_below_the_watermark_are_gone_and_released_ids_stay_refused() {
    let plugins: [&dyn SimulationPlugin; 1] = [&FORCED_LEDGER];
    let mut run = Canwu::new_with_plugins(137, scenario(), &plugins)
        .expect("fixture starts")
        .into_compacted()
        .expect("a compact copy");
    for d in 1..i64::try_from(MINT).expect("small") {
        run.settle_boundary(settle(d)).expect("boundary settles");
        let _ = run.release_evidence().expect("the run releases");
        let records: Vec<DomainRecord> = run
            .domain_records_of_kind(&ledger_kind())
            .cloned()
            .collect();
        let greatest = records
            .iter()
            .map(|record| record.reference.id.clone())
            .max();
        assert!(
            records
                .iter()
                .filter(|record| record.is_deleted())
                .all(|record| Some(&record.reference.id) == greatest.as_ref()),
            "after the release at day {d} no marker sits below the watermark"
        );
    }
    let error = run
        .settle_boundary(settle(i64::try_from(MINT).expect("small")))
        .expect_err("a create with a released identity is refused");
    assert_eq!(
        error.code,
        ErrorCode::DomainRecordIdentityBelowWatermark,
        "{error}"
    );
}

/// A plugin that creates one watermarked kind from two write stages, and
/// registers its record schema before its systems or after them (review r2
/// R6): both registration orders must refuse it.
struct SplitCreates {
    schema_last: bool,
}

fn register_ledger_schema(registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
    let mut ledger = DomainRecordSchema::new(ledger_kind(), DomainRecordClass::Record);
    ledger.identity_reuse = DomainRecordIdentityReuse::Watermarked;
    registrar.register_record_schema(ledger)
}

impl SimulationPlugin for SplitCreates {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000137c3"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        if !self.schema_last {
            register_ledger_schema(registrar)?;
        }
        for (name, phase) in [
            ("a-intake", BoundaryPhase::DomainDeltaProposal),
            ("c-aggregate", BoundaryPhase::StrategicAggregation),
        ] {
            let mut system = BoundarySystemContract::new(name, phase, SystemCadence::Daily);
            system.reads = vec![record_state(ledger_kind())];
            system.writes = vec![record_state(ledger_kind())];
            system.creates = vec![record_state(ledger_kind())];
            system.visibility = StateVisibility::SameBoundary;
            registrar.register_boundary_system(system, checked)?;
        }
        if self.schema_last {
            register_ledger_schema(registrar)?;
        }
        Ok(())
    }
}

static SPLIT_CREATES_SCHEMA_FIRST: SplitCreates = SplitCreates { schema_last: false };
static SPLIT_CREATES_SCHEMA_LAST: SplitCreates = SplitCreates { schema_last: true };

/// Registration refuses a watermarked kind whose creates sit in more than
/// one write stage (review r1 R1, CM Design's ruling (a), narrowed to
/// creates on 2026-12-10), whether the schema comes before the systems or
/// after them; the error names the kind and both create stages.
#[test]
fn a_watermarked_kind_created_in_two_stages_is_refused_at_registration() {
    for plugin in [&SPLIT_CREATES_SCHEMA_FIRST, &SPLIT_CREATES_SCHEMA_LAST] {
        let plugins: [&dyn SimulationPlugin; 1] = [plugin];
        let error = Canwu::new_with_plugins(137, scenario(), &plugins)
            .err()
            .expect("registration refuses the split creates");
        assert_eq!(error.code, ErrorCode::InvalidPluginRegistration, "{error}");
        let kind = ledger_kind().to_string();
        for needle in [
            kind.as_str(),
            "created in two write stages",
            "Ordinary (fixture-watermark.a-intake)",
            "Aggregation (fixture-watermark.c-aggregate)",
        ] {
            assert!(
                error.message.contains(needle),
                "{} names {needle} (schema last: {})",
                error.message,
                plugin.schema_last
            );
        }
        assert!(
            !error.message.contains("  "),
            "{} has no run of spaces",
            error.message
        );
    }
}

/// The lifecycle of [`lifecycle`], split the way a downstream expires
/// entries: a phase-7 system creates and retires, and a phase-12 sweep
/// deletes. `Rogue` also creates from the sweep, which does not declare
/// creates.
#[derive(Clone, Copy)]
enum Sweep {
    Declared,
    Rogue,
}

struct CreateThenSweep {
    schema_last: bool,
    sweep: Sweep,
}

fn ledger_create(n: u64) -> BoundaryDirective {
    mutate(
        DomainRecordMutation::Create {
            record: DomainRecordDraft::new(entry(ledger_kind(), n), json!({ "n": n })),
        },
        "Create the next entry",
    )
}

/// Phase 7: creates entry `b` and retires entry `b - 1`; at boundary 9 it
/// only retires the newest entry, and at boundary 11 it creates past the
/// marker that boundary 10 leaves.
fn create_and_retire(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let retire = |n| {
        mutate(
            DomainRecordMutation::Retire {
                record: entry(ledger_kind(), n),
                expected_version: 1,
                successor: None,
            },
            "Retire an entry",
        )
    };
    let directives = match context.boundary_id.get() {
        1 => vec![ledger_create(1)],
        b @ 2..=8 => vec![ledger_create(b), retire(b - 1)],
        9 => vec![retire(8)],
        11 => vec![ledger_create(9)],
        _ => Vec::new(),
    };
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

/// Phase 12: deletes the entry retired at the boundary before, below the
/// watermark while phase 7 creates past it in the same boundary, and at
/// boundary 10 the greatest entry, whose marker then holds the watermark.
fn sweep(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let delete = |n| {
        mutate(
            DomainRecordMutation::Delete {
                record: entry(ledger_kind(), n),
                expected_version: 2,
            },
            "Delete a retired entry",
        )
    };
    let directives = match context.boundary_id.get() {
        b @ 3..=9 => vec![delete(b - 2)],
        10 => vec![delete(8)],
        _ => Vec::new(),
    };
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

/// A sweep that also creates, past the watermark, without declaring it.
fn rogue_sweep(
    _view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    Ok(BoundaryProposal {
        directives: vec![ledger_create(100)],
        ..BoundaryProposal::default()
    })
}

impl SimulationPlugin for CreateThenSweep {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000137c4"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        if !self.schema_last {
            register_ledger_schema(registrar)?;
        }
        let state = record_state(ledger_kind());
        let mut creator = BoundarySystemContract::new(
            "a-create",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        creator.reads = vec![state.clone()];
        creator.writes = vec![state.clone()];
        creator.creates = vec![state.clone()];
        creator.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(creator, create_and_retire)?;
        let mut sweeper = BoundarySystemContract::new(
            "c-sweep",
            BoundaryPhase::StrategicAggregation,
            SystemCadence::Daily,
        );
        sweeper.reads = vec![state.clone()];
        sweeper.writes = vec![state];
        sweeper.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(
            sweeper,
            match self.sweep {
                Sweep::Declared => sweep,
                Sweep::Rogue => rogue_sweep,
            },
        )?;
        if self.schema_last {
            register_ledger_schema(registrar)?;
        }
        Ok(())
    }
}

static SWEEP_SCHEMA_FIRST: CreateThenSweep = CreateThenSweep {
    schema_last: false,
    sweep: Sweep::Declared,
};
static SWEEP_SCHEMA_LAST: CreateThenSweep = CreateThenSweep {
    schema_last: true,
    sweep: Sweep::Declared,
};
static ROGUE_SWEEP: CreateThenSweep = CreateThenSweep {
    schema_last: false,
    sweep: Sweep::Rogue,
};

/// A watermarked kind created in phase 7 and deleted by a phase-12 sweep
/// registers in both registration orders (CM Design, 2026-12-10), and its
/// markers leave as in one stage: a delete below the watermark in the
/// boundary that creates past it, a retirement and its deletion in other
/// stages, and a delete of the greatest entry, whose marker holds the
/// watermark until a create passes it. A full snapshot then audits the
/// history.
#[test]
fn a_kind_created_in_phase_7_and_swept_in_phase_12_drops_its_markers() {
    for plugin in [&SWEEP_SCHEMA_FIRST, &SWEEP_SCHEMA_LAST] {
        let plugins: [&dyn SimulationPlugin; 1] = [plugin];
        let mut run = Canwu::new_with_plugins(137, scenario(), &plugins)
            .expect("a split lifecycle with one create stage registers");
        for d in 1..=11_i64 {
            run.settle_boundary(settle(d)).expect("boundary settles");
            let ledger = held(run.domain_records_of_kind(&ledger_kind()).cloned());
            let b = d.unsigned_abs();
            let expected = match b {
                1 => (ids(&["0001"]), 0),
                2..=8 => (vec![format!("{:04}", b - 1), format!("{b:04}")], 0),
                // Entry 7 is deleted below the watermark; entry 8 retires.
                9 => (ids(&["0008"]), 0),
                // The greatest entry's marker is the watermark's.
                10 => (ids(&["0008"]), 1),
                // A create past it drops it.
                _ => (ids(&["0009"]), 0),
            };
            assert_eq!(
                ledger, expected,
                "day {d} (schema last: {})",
                plugin.schema_last
            );
        }
        let saved = run.snapshot_json().expect("the snapshot encodes");
        let reloaded = Canwu::from_snapshot_json_with_plugins(&saved, &plugins)
            .expect("the snapshot restores");
        assert_eq!(reloaded.checkpoint_hash(), run.checkpoint_hash());
    }
}

/// A create of a watermarked kind from a system that writes the kind but
/// does not declare its creates fails the boundary, so registration's
/// one-create-stage rule cannot be bypassed.
#[test]
fn an_undeclared_create_of_a_watermarked_kind_fails_the_boundary() {
    let plugins: [&dyn SimulationPlugin; 1] = [&ROGUE_SWEEP];
    let mut run = Canwu::new_with_plugins(137, scenario(), &plugins)
        .expect("a sweep that declares no creates registers");
    let error = run
        .settle_boundary(settle(1))
        .expect_err("the undeclared create fails the boundary");
    assert_eq!(error.code, ErrorCode::UndeclaredStateWrite, "{error}");
    assert!(
        error.message.contains("without declaring its creates"),
        "{error}"
    );
}
