//! Downstream gap G-130: which holders learned a record of a schema since a
//! cut, in one read.
//!
//! `SimulationView::knowledge_arrivals` pages, in holder order, every held
//! entry of the named schemas learned strictly after a cut, as identities
//! and never payloads. A probe system reads it each boundary, paged by its
//! cursor, and checks it against the union of one `FullHistory` knowledge
//! query per holder at the same cut, including the records this boundary
//! staged before the probe's phase; a schema with no arrival after the cut
//! answers with an empty page. A reader without the `canwu.core.knowledge`
//! read is refused, and so is a page size outside the supported range. A
//! full run, a run that seals every boundary, and runs restored from a
//! continuation checkpoint, a snapshot, and a paged checkpoint, and a fork,
//! all read the same pages; an exact replay reaches the same checkpoint.
//!
//! A reader that follows the documented cut rule (cut one minute before its
//! last read's time, and drop the pairs learned at that time it has seen)
//! reports every held arrival once, though phase-13 and next-boundary
//! publications, and a later boundary at the same instant, commit with a
//! learned time its earlier read could not see; a reader that cuts at its
//! last read's time loses them.

#![allow(clippy::too_many_lines, clippy::unnecessary_wraps)]

use canwu_api::{
    ArchiveStoreOutcome, BoundaryContext, BoundaryDirective, BoundaryPhase, BoundaryProposal,
    BoundaryRequest, BoundarySystemContract, BoundarySystemHandler, Canwu, CanwuError, CanwuRun,
    CompactedCanwu, EntityRef, ErrorCode, EventId, EvidenceCursor, KnowledgeArrival,
    KnowledgeArrivalCursor, KnowledgeHistoryView, KnowledgeHolderRef, KnowledgeOrigin,
    KnowledgePublicationGroup, KnowledgeQuery, KnowledgeRecordDraft, KnowledgeRecordId,
    KnowledgeRecordKind, KnowledgeRetention, KnowledgeSchemaId, KnowledgeSubject,
    KnowledgeSubjectSchema, KnowledgeSubjectTarget, KnowledgeSubjectTargetKind,
    KnowledgeSupersession, KnowledgeWriteGrant, MAX_KNOWLEDGE_PAGE_SIZE, PagedRestoreBudget,
    PayloadSchema, PersonId, PluginKnowledgeSchema, PluginRegistrar, Scenario, SimDuration,
    SimTime, SimulationPlugin, SimulationView, StateKey, StatePageBlob, StatePageProvider,
    StatePageStore, StateVisibility, SystemCadence,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

const PLUGIN: &str = "fixture-knowledge-arrivals";
const HOLDERS: u64 = 40;
/// Schemas 0 to 4 are published; schema 5 is registered and never is.
const PUBLISHED: u64 = 5;
const QUIET: u64 = 5;
/// Schema 1 retires what its new entries supersede.
const RETIRING: u64 = 1;
const DAYS: i64 = 12;
const BRANCH_DAY: i64 = 5;

/// What the probe read in the boundaries settled since the last drain.
static READS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

const fn person(index: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(index))
}

fn schema(index: u64) -> KnowledgeSchemaId {
    KnowledgeSchemaId::new(
        KnowledgeRecordKind::new("fixture.arrivals", format!("s{index}")),
        1,
    )
}

fn day(index: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::days(index)
}

/// Every boundary `d`: each published schema `k` with `d + k` even sends
/// one body to the holders `h` with `h + d + k` divisible by three, each
/// entry superseding the holder's current record of the line.
fn publish(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let boundary = context.boundary_id.get();
    let directives = (0..PUBLISHED)
        .filter(|k| (boundary + k).is_multiple_of(2))
        .map(|k| BoundaryDirective::PublishKnowledge {
            visibility: StateVisibility::SameBoundary,
            producer_correlation: None,
            supersession: KnowledgeSupersession::CurrentOnSubjects,
            groups: vec![KnowledgePublicationGroup {
                holders: (1..=HOLDERS)
                    .filter(|h| (h + boundary + k).is_multiple_of(3))
                    .map(person)
                    .collect(),
                records: vec![KnowledgeRecordDraft {
                    schema: schema(k),
                    subjects: vec![KnowledgeSubject {
                        role: "line".to_owned(),
                        target: KnowledgeSubjectTarget::Event(EventId::new(1)),
                    }],
                    payload: json!({ "secret": format!("payload-{boundary}-{k}") }),
                    as_of: None,
                    confidence_per_mille: 1_000,
                    origin: KnowledgeOrigin {
                        method: "fixture.arrivals".to_owned(),
                        evidence: Vec::new(),
                    },
                    supersedes: Vec::new(),
                    contradicts: Vec::new(),
                }],
            }],
            summary: "arrivals".to_owned(),
        })
        .collect();
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

/// Every page of an arrivals read, followed by its cursors.
fn arrivals(
    view: &SimulationView<'_>,
    schemas: &[KnowledgeSchemaId],
    cut: SimTime,
    limit: u32,
) -> Result<Vec<KnowledgeArrival>, CanwuError> {
    let mut listed = Vec::new();
    let mut after: Option<KnowledgeArrivalCursor> = None;
    loop {
        let page = view.knowledge_arrivals(schemas, cut, after.as_ref(), limit)?;
        assert!(page.arrivals.len() <= usize::try_from(limit).unwrap());
        let encoded = serde_json::to_string(&page).expect("a page encodes");
        assert!(
            !encoded.contains("payload"),
            "an arrival never carries a payload"
        );
        listed.extend(page.arrivals);
        match page.next {
            Some(next) => after = Some(next),
            None => return Ok(listed),
        }
    }
}

/// One `FullHistory` knowledge query per holder, in holder order, as
/// arrivals. A knowledge page names holder-local IDs only, so the global ID
/// is left zero.
fn per_holder_union(
    view: &SimulationView<'_>,
    schemas: &[KnowledgeSchemaId],
    cut: SimTime,
) -> Result<Vec<KnowledgeArrival>, CanwuError> {
    let mut union = Vec::new();
    for holder in (1..=HOLDERS).map(person) {
        let page = view.knowledge_records(
            holder.clone(),
            &KnowledgeQuery {
                schemas: schemas.to_vec(),
                learned_after: Some(cut),
                view: KnowledgeHistoryView::FullHistory,
                limit: MAX_KNOWLEDGE_PAGE_SIZE,
                ..KnowledgeQuery::default()
            },
        )?;
        assert!(page.next.is_none(), "the fixture's holders fit one page");
        union.extend(page.records.into_iter().map(|record| KnowledgeArrival {
            holder: holder.clone(),
            record: KnowledgeRecordId::new(0),
            local: record.id,
            schema: record.schema,
            learned_at: record.learned_at,
        }));
    }
    Ok(union)
}

/// The arrivals with their global IDs zeroed, to compare with
/// [`per_holder_union`], which names only local IDs.
fn by_local(arrivals: &[KnowledgeArrival]) -> Vec<KnowledgeArrival> {
    arrivals
        .iter()
        .cloned()
        .map(|mut arrival| {
            arrival.record = KnowledgeRecordId::new(0);
            arrival
        })
        .collect()
}

/// Reads, before this boundary's phase-7 commit and after its phase-4
/// publications: the arrivals after the boundary two days back, for two
/// named schemas, for every schema named, and for every schema (none
/// named), each paged at two sizes and checked against the per-holder
/// union; the quiet schema's empty page; and the refused page sizes.
fn probe(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let now = view.time();
    let cut = SimTime::from_minutes(now.as_minutes() - SimDuration::days(2).as_minutes());
    let named = vec![schema(RETIRING), schema(3)];
    let every: Vec<_> = (0..=QUIET).map(schema).collect();
    let mut read = Vec::new();
    for schemas in [named, every, Vec::new()] {
        let paged = arrivals(view, &schemas, cut, 7)?;
        assert_eq!(
            arrivals(view, &schemas, cut, MAX_KNOWLEDGE_PAGE_SIZE)?,
            paged
        );
        assert_eq!(
            by_local(&paged),
            per_holder_union(view, &schemas, cut)?,
            "boundary {}: the arrivals of {schemas:?} differ from the per-holder union",
            context.boundary_id.get()
        );
        read.push(serde_json::to_value(&paged).expect("arrivals encode"));
    }
    assert!(
        arrivals(view, &[schema(QUIET)], SimTime::EPOCH, 1)?.is_empty(),
        "a schema no one learned has no arrival"
    );
    for limit in [0, MAX_KNOWLEDGE_PAGE_SIZE + 1] {
        assert_eq!(
            view.knowledge_arrivals(&[], cut, None, limit)
                .expect_err("the page size is refused")
                .code,
            ErrorCode::KnowledgeLimitExceeded
        );
    }
    READS
        .lock()
        .expect("the read log is not poisoned")
        .push(json!({ "boundary": context.boundary_id.get(), "read": read }));
    Ok(BoundaryProposal::default())
}

/// A system that did not declare the knowledge read is refused.
fn ungranted(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let refused = view
        .knowledge_arrivals(&[schema(0)], SimTime::EPOCH, None, 10)
        .expect_err("a reader without the knowledge read is refused");
    assert_eq!(refused.code, ErrorCode::UndeclaredStateRead);
    Ok(BoundaryProposal::default())
}

struct ArrivalsFixture;

impl SimulationPlugin for ArrivalsFixture {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "0000000000000000000000000000000000000000000000000000000000013001"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        for index in 0..=QUIET {
            registrar.register_knowledge_schema(PluginKnowledgeSchema {
                id: schema(index),
                schema_hash: format!("{:064x}", 0x0001_3010 + index),
                writable: true,
                payload_schema: PayloadSchema::Any,
                subjects: vec![KnowledgeSubjectSchema {
                    role: "line".to_owned(),
                    targets: vec![KnowledgeSubjectTargetKind::Event],
                    required: true,
                    multiple: false,
                }],
                retention: if index == RETIRING {
                    KnowledgeRetention::RetireWhenSuperseded
                } else {
                    KnowledgeRetention::Keep
                },
            })?;
        }
        let mut publishing = BoundarySystemContract::new(
            "a-publish",
            BoundaryPhase::PerceptionAndAttentionRefresh,
            SystemCadence::Daily,
        );
        publishing.reads = vec![StateKey::core_knowledge()];
        publishing.knowledge_writes = (0..PUBLISHED)
            .map(|index| KnowledgeWriteGrant {
                schema: schema(index),
                visibilities: vec![StateVisibility::SameBoundary],
            })
            .collect();
        registrar.register_boundary_system(publishing, publish)?;
        let mut probing = BoundarySystemContract::new(
            "b-probe",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        probing.reads = vec![StateKey::core_knowledge()];
        registrar.register_boundary_system(probing, probe)?;
        let refused = BoundarySystemContract::new(
            "c-ungranted",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        registrar.register_boundary_system(refused, ungranted)
    }
}

fn plugins() -> [&'static dyn SimulationPlugin; 1] {
    [&ArrivalsFixture]
}

fn new_run() -> Canwu {
    let scenario = Scenario::new(
        SimTime::EPOCH,
        (1..=HOLDERS)
            .map(|index| EntityRef::Person(PersonId::new(index)))
            .collect(),
    );
    Canwu::new_with_plugins(130, scenario, &plugins()).expect("the fixture run starts")
}

#[derive(Default)]
struct PageStore(RefCell<BTreeMap<String, StatePageBlob>>);

impl StatePageProvider for PageStore {
    fn load_state_page(&self, page_id: &str) -> Result<Option<StatePageBlob>, CanwuError> {
        Ok(self.0.borrow().get(page_id).cloned())
    }
}

impl StatePageStore for PageStore {
    fn store_state_page(&self, page: &StatePageBlob) -> Result<ArchiveStoreOutcome, CanwuError> {
        page.validate()?;
        let mut pages = self.0.borrow_mut();
        if pages.contains_key(&page.page_id) {
            return Ok(ArchiveStoreOutcome::AlreadyPresent);
        }
        pages.insert(page.page_id.clone(), page.clone());
        Ok(ArchiveStoreOutcome::Stored)
    }
}

enum Run {
    Full(Canwu),
    /// A compact run, sealing after every boundary when `seals` is set.
    Compact {
        run: CompactedCanwu,
        seals: bool,
    },
}

impl Run {
    fn handle(&self) -> &dyn CanwuRun {
        match self {
            Self::Full(run) => run,
            Self::Compact { run, .. } => run,
        }
    }

    /// Settles one boundary and returns what the probe read in it. The
    /// release continuation gate runs every handler again, on its shadow
    /// run and when it replays the run's journal, which logs the reads of
    /// earlier boundaries again too: only the reads logged for the boundary
    /// just settled count, and every one of them must read the same.
    fn settle(&mut self, day_index: i64) -> Value {
        READS.lock().expect("the read log is not poisoned").clear();
        let request = BoundaryRequest::at(day(day_index)).with_cadence(SystemCadence::Daily);
        let receipt = match self {
            Self::Full(run) => run.settle_boundary(request).expect("the boundary settles"),
            Self::Compact { run, seals } => {
                let receipt = run.settle_boundary(request).expect("the boundary settles");
                if *seals {
                    run.seal_evidence().expect("the run seals");
                }
                receipt
            }
        };
        let settled = receipt.boundary_id.get();
        let reads: Vec<Value> =
            std::mem::take(&mut *READS.lock().expect("the read log is not poisoned"))
                .into_iter()
                .filter(|read| read["boundary"] == json!(settled))
                .collect();
        let first = reads.first().cloned().expect("the probe ran");
        assert!(
            reads.iter().all(|read| *read == first),
            "every run of the probe read the same"
        );
        first
    }
}

/// The run restored from a paged checkpoint of `full` and its journal.
fn paged_restore(full: &Canwu) -> Canwu {
    let store = PageStore::default();
    let prepared = full
        .prepare_paged_checkpoint(None, &store)
        .expect("the paged checkpoint prepares");
    prepared.store_and_verify(&store).expect("the pages store");
    let segments = vec![
        full.journal_segment_since(EvidenceCursor::default())
            .expect("the evidence journal"),
    ];
    Canwu::from_paged_checkpoint_and_journal_with_plugins(
        &prepared.checkpoint,
        &store,
        segments,
        &plugins(),
        PagedRestoreBudget::DEFAULT,
    )
    .expect("the run restores from its paged checkpoint")
}

#[test]
fn arrivals_equal_per_holder_queries_in_every_run() {
    let mut runs = vec![
        ("full", Run::Full(new_run())),
        (
            "sealed",
            Run::Compact {
                run: new_run().into_compacted().expect("the run compacts"),
                seals: true,
            },
        ),
    ];
    let mut arrivals_seen = 0;
    for day_index in 0..DAYS {
        if day_index == BRANCH_DAY {
            let Run::Full(full) = &runs[0].1 else {
                unreachable!("the first run is the full one")
            };
            let (checkpoint, hash) = full
                .continuation_checkpoint()
                .expect("the continuation checkpoint builds");
            let restored = CompactedCanwu::from_continuation_checkpoint_verified(
                checkpoint,
                &hash,
                &plugins(),
            )
            .expect("the run restores from its continuation checkpoint");
            let reloaded = Canwu::from_snapshot_json_with_plugins(
                &full.snapshot_json().expect("the snapshot encodes"),
                &plugins(),
            )
            .expect("the run reloads from its snapshot");
            let paged = paged_restore(full);
            let fork = full.fork();
            runs.push((
                "continuation",
                Run::Compact {
                    run: restored,
                    seals: false,
                },
            ));
            runs.push(("reloaded", Run::Full(reloaded)));
            runs.push(("paged", Run::Full(paged)));
            runs.push(("fork", Run::Full(fork)));
        }
        let mut expected: Option<Value> = None;
        for (name, run) in &mut runs {
            let read = run.settle(day_index);
            match &expected {
                None => expected = Some(read),
                Some(first) => assert_eq!(&read, first, "{name}, day {day_index}: runs disagree"),
            }
        }
        let read = &expected.expect("a run settled")["read"];
        arrivals_seen += read[2].as_array().map_or(0, Vec::len);
    }
    assert!(
        arrivals_seen > 100,
        "the probe saw arrivals ({arrivals_seen}) across the days"
    );
    let first_checkpoint = runs[0].1.handle().checkpoint_hash().to_owned();
    for (name, run) in &runs {
        if let Run::Full(run) = run {
            assert_eq!(
                run.checkpoint_hash(),
                first_checkpoint,
                "{name}: the full runs end at the same checkpoint"
            );
        }
    }
    let Run::Full(full) = &runs[0].1 else {
        unreachable!("the first run is the full one")
    };
    let replayed = Canwu::replay_from_journal(&plugins(), &full.replay_journal())
        .expect("the run replays exactly");
    assert_eq!(replayed.checkpoint_hash(), full.checkpoint_hash());
}

const CUT_PLUGIN: &str = "fixture-knowledge-arrivals-cut";
const CUT_HOLDERS: u64 = 6;

fn cut_schema() -> KnowledgeSchemaId {
    KnowledgeSchemaId::new(KnowledgeRecordKind::new("fixture.arrivals-cut", "news"), 1)
}

type Pair = (KnowledgeHolderRef, KnowledgeRecordId);

/// What the cut-rule reader knew after one boundary's read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CutRead {
    /// The boundary's time.
    at: SimTime,
    /// What the rule remembers: the pairs seen with a learned time of this
    /// read's time, the one the next read cuts a minute before.
    remembered: BTreeMap<Pair, SimTime>,
    /// Every pair the rule has reported, each once.
    reported: BTreeSet<Pair>,
    /// Every pair a cut at the last read's time has seen.
    naive: BTreeSet<Pair>,
}

/// The cut reader's reads, by boundary ID. The release continuation gate
/// calls the reader again for a boundary already read (on its shadow run and
/// when it replays the journal); such a call recomputes the read from the
/// record before it and must find the same.
static CUT_READS: Mutex<BTreeMap<u64, CutRead>> = Mutex::new(BTreeMap::new());

/// One record of the news schema for each holder, in one-holder groups.
fn news(
    context: &BoundaryContext,
    visibility: StateVisibility,
    tag: &str,
) -> Result<BoundaryProposal, CanwuError> {
    Ok(BoundaryProposal {
        directives: vec![BoundaryDirective::PublishKnowledge {
            visibility,
            producer_correlation: None,
            supersession: KnowledgeSupersession::Explicit,
            groups: (1..=CUT_HOLDERS)
                .map(|holder| KnowledgePublicationGroup {
                    holders: vec![person(holder)],
                    records: vec![KnowledgeRecordDraft {
                        schema: cut_schema(),
                        subjects: vec![KnowledgeSubject {
                            role: "line".to_owned(),
                            target: KnowledgeSubjectTarget::Event(EventId::new(2)),
                        }],
                        payload: json!({ "tag": tag, "boundary": context.boundary_id.get() }),
                        as_of: None,
                        confidence_per_mille: 1_000,
                        origin: KnowledgeOrigin {
                            method: "fixture.arrivals-cut".to_owned(),
                            evidence: Vec::new(),
                        },
                        supersedes: Vec::new(),
                        contradicts: Vec::new(),
                    }],
                })
                .collect(),
            summary: tag.to_owned(),
        }],
        ..BoundaryProposal::default()
    })
}

/// Phase 4, visible from phase 5 of its own boundary.
fn early_news(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    news(context, StateVisibility::SameBoundary, "early")
}

/// Phase 4, visible from the next boundary, learned at this one.
fn whispered_news(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    news(context, StateVisibility::NextBoundary, "whisper")
}

/// Phase 13, after this boundary's phase-7 reader ran.
fn late_news(
    _view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    news(context, StateVisibility::SameBoundary, "late")
}

/// Phase 7, every boundary: reads by the documented cut rule and by a cut
/// at the last read's time, and checks that the rule has reported every
/// arrival visible now, none twice, remembering only the pairs learned at
/// or after its cut.
fn cut_reader(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let schemas = [cut_schema()];
    let read = |cut: SimTime| -> Result<Vec<KnowledgeArrival>, CanwuError> {
        arrivals(view, &schemas, cut, 7)
    };
    let first = SimTime::from_minutes(i64::MIN);
    let everything: BTreeSet<Pair> = read(first)?
        .into_iter()
        .map(|arrival| (arrival.holder, arrival.record))
        .collect();
    let boundary = context.boundary_id.get();
    let mut reads = CUT_READS.lock().expect("the cut reads are not poisoned");
    let previous = reads
        .range(..boundary)
        .next_back()
        .map(|(_, read)| read.clone());
    let (rule_cut, naive_cut) = previous.as_ref().map_or((first, first), |previous| {
        (
            SimTime::from_minutes(previous.at.as_minutes() - 1),
            previous.at,
        )
    });
    let mut next = CutRead {
        at: view.time(),
        remembered: previous
            .as_ref()
            .map(|previous| previous.remembered.clone())
            .unwrap_or_default(),
        reported: previous
            .as_ref()
            .map(|previous| previous.reported.clone())
            .unwrap_or_default(),
        naive: previous
            .as_ref()
            .map(|previous| previous.naive.clone())
            .unwrap_or_default(),
    };
    for arrival in read(rule_cut)? {
        assert!(arrival.learned_at > rule_cut);
        let pair = (arrival.holder, arrival.record);
        if next
            .remembered
            .insert(pair.clone(), arrival.learned_at)
            .is_none()
        {
            assert!(
                next.reported.insert(pair),
                "boundary {boundary}: the cut rule reports no arrival twice"
            );
        }
    }
    assert_eq!(
        next.reported, everything,
        "boundary {boundary}: the cut rule has reported every arrival"
    );
    // The next read cuts one minute before this one: only the pairs
    // learned at this read's time are still needed.
    next.remembered
        .retain(|_, learned_at| *learned_at >= next.at);
    next.naive.extend(
        read(naive_cut)?
            .into_iter()
            .map(|arrival| (arrival.holder, arrival.record)),
    );
    match reads.get(&boundary) {
        Some(recorded) => assert_eq!(
            recorded, &next,
            "boundary {boundary}: a call again reads the same"
        ),
        None => {
            reads.insert(boundary, next);
        }
    }
    Ok(BoundaryProposal::default())
}

struct CutFixture;

impl SimulationPlugin for CutFixture {
    fn name(&self) -> &'static str {
        CUT_PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "0000000000000000000000000000000000000000000000000000000000013002"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        registrar.register_knowledge_schema(PluginKnowledgeSchema {
            id: cut_schema(),
            schema_hash: format!("{:064x}", 0x0001_3020),
            writable: true,
            payload_schema: PayloadSchema::Any,
            subjects: vec![KnowledgeSubjectSchema {
                role: "line".to_owned(),
                targets: vec![KnowledgeSubjectTargetKind::Event],
                required: true,
                multiple: false,
            }],
            retention: KnowledgeRetention::Keep,
        })?;
        for (name, phase, handler) in [
            (
                "a-early",
                BoundaryPhase::PerceptionAndAttentionRefresh,
                early_news as BoundarySystemHandler,
            ),
            (
                "a-whisper",
                BoundaryPhase::PerceptionAndAttentionRefresh,
                whispered_news,
            ),
            (
                "z-late",
                BoundaryPhase::PerspectiveAndReportMaterialization,
                late_news,
            ),
        ] {
            let mut contract = BoundarySystemContract::new(name, phase, SystemCadence::Daily);
            contract.reads = vec![StateKey::core_knowledge()];
            contract.knowledge_writes = vec![KnowledgeWriteGrant {
                schema: cut_schema(),
                visibilities: vec![StateVisibility::SameBoundary, StateVisibility::NextBoundary],
            }];
            registrar.register_boundary_system(contract, handler)?;
        }
        let mut reading = BoundarySystemContract::new(
            "b-reader",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        reading.reads = vec![StateKey::core_knowledge()];
        registrar.register_boundary_system(reading, cut_reader)
    }
}

/// R4 and R7: a reader that cuts one minute before its last read's time and
/// drops the pairs it remembers (every pair learned at that time, from every
/// boundary at it) reports every arrival at every read and none twice,
/// including phase-13 and next-boundary publications, and including two
/// boundaries at one instant (day 3 settles twice), each publishing, with a
/// read after both. A reader that cuts at its last read's time loses them.
#[test]
fn the_cut_rule_loses_no_arrival() {
    let scenario = Scenario::new(
        SimTime::EPOCH,
        (1..=CUT_HOLDERS)
            .map(|index| EntityRef::Person(PersonId::new(index)))
            .collect(),
    );
    let mut run =
        Canwu::new_with_plugins(131, scenario, &[&CutFixture]).expect("the cut fixture run starts");
    let mut boundaries = Vec::new();
    for day_index in [0, 1, 2, 3, 3, 4, 5, 6, 7] {
        let receipt = run
            .settle_boundary(BoundaryRequest::at(day(day_index)).with_cadence(SystemCadence::Daily))
            .expect("the boundary settles");
        boundaries.push(receipt.boundary_id.get());
    }
    let reads = CUT_READS.lock().expect("the cut reads are not poisoned");
    let per_boundary = usize::try_from(CUT_HOLDERS).unwrap();
    // The reader read once at each boundary, the two of day 3 included.
    assert_eq!(reads.keys().copied().collect::<Vec<_>>(), boundaries);
    let at = |index: usize| &reads[&boundaries[index]];
    assert_eq!(at(3).at, at(4).at, "two boundaries share day 3");
    // After the second day-3 boundary the rule remembers the pairs learned
    // on day 3 from both boundaries: early, whispered, and late news of the
    // first, early news of the second.
    assert_eq!(at(4).remembered.len(), 4 * per_boundary);
    // The read after both (day 4) reports the second's whispered and late
    // news and day 4's early news, and nothing of the first again.
    assert_eq!(
        at(5).reported.len() - at(4).reported.len(),
        3 * per_boundary
    );
    // At the last read: early, whispered, and late news of the eight
    // boundaries before it, and the last one's early news.
    let last = at(boundaries.len() - 1);
    assert_eq!(
        last.reported.len(),
        (boundaries.len() - 1) * 3 * per_boundary + per_boundary
    );
    // A cut at the last read's time sees only each boundary's early news
    // learned after the boundary before it: none at the second day-3
    // boundary.
    assert_eq!(last.naive.len(), (boundaries.len() - 1) * per_boundary);
}
