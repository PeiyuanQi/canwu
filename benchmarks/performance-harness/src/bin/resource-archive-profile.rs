//! Resource archive profile: what a cold lookup, an archive commit, and the
//! restore audit cost as the archive grows, and what one boundary costs
//! against a hot terminal backlog.
//!
//! Every archived record is a copy of one rejected operation outcome with its
//! own operation key, placed in the hot root directly so that building a large
//! archive does not pay one whole-root validation per record. Commits go
//! through `prepare_resource_archive` and `store_and_verify`; the archive
//! commit that a boundary applies is reproduced on the public state fields.
//! The backlog cases settle real boundaries through the resource plugin.
//!
//! **The archive horizon (G-140, design revision 8, §11 test 26).** The
//! horizon cases drive a real opted-in run through the shared host driver
//! (`resource_horizon_host.rs`): daily boundaries, 30-day months, the
//! month-end ordinary commit on day 0 (and day 15 with two a month), the
//! month's advance opening on day 1, one horizon step a day until the
//! advance has closed and its prune pass has ended. Every step is prepared
//! with `prepare_resource_archive_horizon` and enqueued with
//! `enqueue_resource_archive` on the caller's thread, and both are timed
//! with the store bytes they read and write. The cases (`--preset full` or
//! `horizon`; `--horizon-groups` picks groups):
//!
//! - `carry`: one advance's carry chunks, dense (consecutive records,
//!   256-record source blobs) and scattered (one carried record per 30 KB
//!   source blob of 27 records, and per 280 KB blob of 256), aiming at 1,024
//!   and 2,048 carried records, with the suggested budget and with none.
//!   The carry a scattered case can reach is what its leaving month holds;
//!   it is printed beside the target.
//! - `scale-a`: 2,000 leaving records and about 1,000 filter keys a month
//!   (half outcomes), carries of 1,000, 2,000 and 7,000, dense and
//!   scattered, a filter of 10^6, both budgets.
//! - `limit`: each cell of §5's limit table at its stated figure, two
//!   ordinary commits a month, a filter of 10^6.
//! - `cm` and `cm3`: CM's measured rate (800 records a month) and three
//!   times it (2,400), at **both** outcome shares (half: 1,200 keys / 2,400
//!   records at ×3; all: 2,400 / 2,400), with `C` = 0, `N` and 3.5`N`. CM's
//!   plan is three times the rate with a carry of at most `N` (CM Design,
//!   2026-12-17): its cells, and `cm` at every carry, are held to CM's STOP
//!   line of 14 horizon steps a month; `cm3` at 3.5`N` is a printed stress
//!   row, its steps printed by kind.
//! - `pause`: scale A with a six-month pause in advances; the second
//!   advance after it is the large one.
//! - `search`: the measured limit (below).
//!
//! **How steps are counted.** The headline is **horizon steps a month,
//! measured**: the applied horizon steps of one advance from its opening to
//! the end of its prune pass (advance, close and pass together; one advance
//! a month), counted from the receipts of the commits that applied, never
//! computed. Beside it the case prints §5's formula for the same advance,
//! `⌈C/1,024⌉ + K/570 + N/3,000 + 1`, with `C`, `K` and `N` measured on that
//! advance (records carried, filter keys its close added, records its cut
//! removed), and the difference. The formula is an upper estimate (review
//! r8, N33): a measured figure 1-2 steps under it is expected. CM's STOP
//! counts the measured figure. The archive boundaries a month (steps plus
//! ordinary commits) are printed too, against 30.
//!
//! Only steady advances are reported: from the second advance that moved
//! the cut (the first removes more than a month), after the filter was
//! raised to its size, and, for a carry target, once the carry reached 95 %
//! of it (a carried record leaves again about `H + 1` months later, so a
//! carry of 3.5`N` builds up over about three such cycles).
//!
//! **Thresholds that send a figure to CM Design or trip CM's STOP:**
//!
//! - CM rates in CM's plan: measured horizon steps a month **over 14**
//!   (CM's STOP); on those cells and the stress row, an advance and its
//!   prune pass that do not end before the month-end save (CM's STOP);
//! - the measured limit, the largest `K` whose measured steps a month stay
//!   within **28** (two ordinary commits in 30 boundaries), **under 90 %** of
//!   the stated figure (review r8, N33: a single run at the stated limit
//!   lands at 28 ± 1-2 by noise, so the trigger is the searched limit, not
//!   one run);
//! - with the suggested budget (1,024 records, 8 MiB read, 2 MiB write), any
//!   applied step's enqueue **over 100 ms**, forced or not (CM Design's
//!   D2 (5): a forced step, one that took a unit over what the budget had
//!   left, counts against the line like any other and is named as forced).
//!
//! Every applied step of a measured advance is also printed to stderr: its
//! enqueue time, whether it was forced, and the bytes the prepare estimated
//! beside the bytes the enqueue measured, read and written (CM Design's
//! D4), so an estimate that undercounts shows.

use canwu_api::{
    BoundaryRequest, Canwu, EntityRef, KnowledgeHolderRef, PersonId, Scenario, SimTime,
};
use canwu_resource::{
    PreparedResourceArchiveBatchV1, RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
    RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, ResourceAllocationRequestV1,
    ResourceArchiveIndexDirectoryV1, ResourceArchiveLookupPageV1, ResourceArchiveRetentionHandleV1,
    ResourceArchiveRetentionPhaseV1, ResourceArchiveStore, ResourceCancelDemandRequestV1,
    ResourceDemandId, ResourceError, ResourceLimitsV1, ResourceOperationKey,
    ResourceOperationOutcome, ResourceOperationOutcomeId, ResourceOperationRequestV1,
    ResourcePlugin, ResourceRevision, ResourceState, ResourceTerminalRecordKeyV1,
    archived_resource_operation_outcome, canonical_digest, enqueue_resource_allocation,
    resource_state, validate_resource_archive_store,
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

#[path = "../resource_horizon_host.rs"]
#[allow(dead_code)]
mod host;

use canwu_resource::ResourceArchiveStepBudgetV1;
use host::{AdvanceRecord, Carry, Host, HostConfig, HostResult, Mix, Ordinary};

/// An in-memory archive store that copies the bytes of every object it
/// serves and counts loads, load bytes, and first-time stored bytes.
#[derive(Default)]
struct ProfileStore {
    objects: RefCell<BTreeMap<(String, String), Vec<u8>>>,
    loads: Cell<u64>,
    loaded_bytes: Cell<u64>,
    stored_bytes: RefCell<BTreeMap<String, u64>>,
}

impl ResourceArchiveStore for ProfileStore {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), ResourceError> {
        let key = (namespace.to_owned(), object_id.to_owned());
        if self
            .objects
            .borrow_mut()
            .insert(key, bytes.to_vec())
            .is_none()
        {
            *self
                .stored_bytes
                .borrow_mut()
                .entry(namespace.to_owned())
                .or_default() += bytes.len() as u64;
        }
        Ok(())
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        self.loads.set(self.loads.get() + 1);
        let value = self
            .objects
            .borrow()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned();
        if let Some(value) = &value {
            self.loaded_bytes
                .set(self.loaded_bytes.get() + value.len() as u64);
        }
        Ok(value)
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        Ok(())
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        Ok(())
    }
}

fn operation_key(label: &str, index: usize) -> Result<ResourceOperationKey, ResourceError> {
    ResourceOperationKey::new(format!("profile:{label}:{index}"))
}

/// One real operation: cancelling a demand that does not exist settles as a
/// durable rejection and leaves one terminal outcome.
fn reject(
    state: &mut ResourceState,
    label: &str,
    index: usize,
) -> Result<ResourceOperationOutcome, ResourceError> {
    state.apply_operation(&ResourceOperationRequestV1::CancelDemand(
        ResourceCancelDemandRequestV1 {
            operation_key: operation_key(label, index)?,
            demand: ResourceDemandId::new(format!("profile:missing:{index}"))?,
            expected_demand_revision: ResourceRevision::INITIAL,
        },
    ))
}

fn template() -> Result<ResourceOperationOutcome, Box<dyn Error>> {
    let mut state = ResourceState::empty(ResourceLimitsV1::canonical())?;
    Ok(reject(&mut state, "template", 0)?)
}

/// Adds one hot terminal outcome: `template` under its own operation key.
fn add_hot_outcome(
    state: &mut ResourceState,
    template: &ResourceOperationOutcome,
    index: usize,
) -> Result<(), ResourceError> {
    let mut outcome = template.clone();
    outcome.operation_key = operation_key("archived", index)?;
    outcome.id = ResourceOperationOutcomeId::new(format!(
        "resource:outcome:{}:{}",
        outcome.operation_key.as_str().replace(':', "-"),
        &outcome.request_digest[..16]
    ))?;
    outcome.sequence = state.next_admitted_sequence;
    state.next_admitted_sequence += 1;
    outcome.semantic_digest.clear();
    outcome.semantic_digest = canonical_digest("canwu.resource.operation-outcome.v1", &outcome)?;
    state.terminal_archive_candidates.insert(
        outcome.sequence,
        ResourceTerminalRecordKeyV1::Outcome(outcome.operation_key.clone()),
    );
    state
        .outcomes
        .insert(outcome.operation_key.clone(), outcome);
    Ok(())
}

/// Moves the archive head to a stored commit, as the commit boundary does.
fn apply_commit(
    state: &mut ResourceState,
    prepared: &PreparedResourceArchiveBatchV1,
) -> Result<(), ResourceError> {
    state.outcomes.clear();
    state.terminal_archive_candidates.clear();
    state.refresh_hot_terminal_ledger()?;
    state.archive_head.revision += 1;
    state.archive_head.directory_root = Some(prepared.directory.id.clone());
    state.archive_head.archived_record_count += prepared.selected.len() as u64;
    state.archive_head.semantic_digest.clear();
    state.archive_head.semantic_digest =
        canonical_digest("canwu.resource.archive-head.v1", &state.archive_head)?;
    Ok(())
}

fn milliseconds(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

/// Pages and bytes of the lookup index the archive head reaches.
fn live_lookup_index(
    state: &ResourceState,
    store: &ProfileStore,
) -> Result<(u64, u64), Box<dyn Error>> {
    let root = state
        .archive_head
        .directory_root
        .clone()
        .ok_or("the profile archive has no head")?;
    let objects = store.objects.borrow();
    let directory: ResourceArchiveIndexDirectoryV1 = serde_json::from_slice(
        objects
            .get(&(RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(), root))
            .ok_or("the head directory is missing")?,
    )?;
    let mut pending = vec![directory.lookup_root];
    let (mut pages, mut bytes) = (0_u64, 0_u64);
    while let Some(id) = pending.pop() {
        let raw = objects
            .get(&(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE.to_owned(), id))
            .ok_or("a lookup page is missing")?;
        pages += 1;
        bytes += raw.len() as u64;
        let page: ResourceArchiveLookupPageV1 = serde_json::from_slice(raw)?;
        pending.extend(page.children.into_values());
    }
    Ok((pages, bytes))
}

/// Archives `commits` commits of `per_commit` records and measures the
/// archive they leave.
fn archive_case(
    template: &ResourceOperationOutcome,
    commits: usize,
    per_commit: usize,
    audit: bool,
) -> Result<Value, Box<dyn Error>> {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = per_commit.max(limits.max_archive_candidates);
    limits.max_archive_maintenance_receipts = limits
        .max_archive_candidates
        .max(limits.max_archive_maintenance_receipts);
    let mut state = ResourceState::empty(limits)?;
    let store = ProfileStore::default();
    let (mut last_prepare_ms, mut last_store_and_verify_ms) = (0.0, 0.0);
    let (mut lookup_pages_written, mut lookup_pages_superseded) = (0_usize, 0_usize);
    for commit in 0..commits {
        for record in 0..per_commit {
            add_hot_outcome(&mut state, template, commit * per_commit + record)?;
        }
        // The candidates were placed directly: count them in the ledger.
        state.refresh_hot_terminal_ledger()?;
        let started = Instant::now();
        let prepared = state.prepare_resource_archive(per_commit, &store)?;
        last_prepare_ms = milliseconds(started);
        let started = Instant::now();
        prepared.store_and_verify(&store)?;
        last_store_and_verify_ms = milliseconds(started);
        lookup_pages_written += prepared.lookup_pages.len();
        lookup_pages_superseded += prepared.superseded_lookup_pages.len();
        apply_commit(&mut state, &prepared)?;
    }
    let records = commits * per_commit;

    // A miss: keys the archive never held, each on its own index path.
    let absent = (0..2_000)
        .map(|index| operation_key("absent", index))
        .collect::<Result<Vec<_>, _>>()?;
    store.loads.set(0);
    store.loaded_bytes.set(0);
    let started = Instant::now();
    let mut lookups = 0_usize;
    while lookups < absent.len() || started.elapsed().as_millis() < 300 {
        let key = &absent[lookups % absent.len()];
        if archived_resource_operation_outcome(&state, &store, key)?
            .as_found()
            .is_some()
        {
            return Err("a key that was never archived resolved".into());
        }
        lookups += 1;
    }
    let miss_microseconds = started.elapsed().as_secs_f64() * 1_000_000.0 / lookups as f64;
    let miss_objects = store.loads.get() as f64 / lookups as f64;
    let miss_bytes = store.loaded_bytes.get() as f64 / lookups as f64;

    // A hit on the oldest record.
    let oldest = operation_key("archived", 0)?;
    let started = Instant::now();
    let hit = archived_resource_operation_outcome(&state, &store, &oldest)?;
    let oldest_hit_microseconds = started.elapsed().as_secs_f64() * 1_000_000.0;
    if hit.as_found().is_none() {
        return Err("the oldest archived key did not resolve".into());
    }

    let (live_pages, live_bytes) = live_lookup_index(&state, &store)?;
    let stored = store.stored_bytes.borrow();
    let lookup_bytes = stored
        .get(RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE)
        .copied()
        .unwrap_or_default();
    let other_bytes: u64 = stored
        .iter()
        .filter(|(namespace, _)| namespace.as_str() != RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE)
        .map(|(_, bytes)| *bytes)
        .sum();
    let audit_ms = if audit {
        let started = Instant::now();
        validate_resource_archive_store(&state, &store)?;
        Some(milliseconds(started))
    } else {
        None
    };
    Ok(json!({
        "archived_records": records,
        "commits": commits,
        "records_per_commit": per_commit,
        "miss_microseconds": miss_microseconds,
        "miss_objects_read": miss_objects,
        "miss_bytes_read": miss_bytes,
        "oldest_hit_microseconds": oldest_hit_microseconds,
        "last_prepare_ms": last_prepare_ms,
        "last_store_and_verify_ms": last_store_and_verify_ms,
        "lookup_bytes_written_per_record": lookup_bytes as f64 / records as f64,
        "other_bytes_written_per_record": other_bytes as f64 / records as f64,
        "lookup_pages_written": lookup_pages_written,
        "lookup_pages_superseded": lookup_pages_superseded,
        "live_lookup_pages": live_pages,
        "live_lookup_bytes_per_record": live_bytes as f64 / records as f64,
        "restore_audit_ms": audit_ms,
    }))
}

/// One boundary against a root that holds `backlog` hot terminal records.
///
/// Each sampled boundary settles one requester-scoped allocation pass through
/// the resource plugin. The requester owns no demand, so the pass is a
/// durable rejection: one operation, one new terminal outcome. Only
/// `settle_boundary` is timed, and the evidence that boundary appends to the
/// journal is measured as encoded JSON. The same operation applied to a
/// detached copy of the root is reported as the state-level share.
fn backlog_case(
    template: &ResourceOperationOutcome,
    backlog: usize,
) -> Result<Value, Box<dyn Error>> {
    const SAMPLES: usize = 5;
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES;
    limits.max_archive_maintenance_receipts = ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES;
    let mut state = ResourceState::empty(limits)?;
    for index in 0..backlog {
        add_hot_outcome(&mut state, template, index)?;
    }
    state.refresh_hot_terminal_ledger()?;
    state.validate()?;
    let resource_root_bytes = serde_json::to_vec(&state)?.len();

    let mut detached = state.clone();
    let started = Instant::now();
    for index in 0..SAMPLES {
        reject(&mut detached, "detached", index)?;
    }
    let state_operation_ms = milliseconds(started) / SAMPLES as f64;

    let requester = KnowledgeHolderRef::Person(PersonId::new(1));
    let plugin = ResourcePlugin::default();
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(state.into_records()?);
    let mut canwu = Canwu::new_with_plugins(0x00CA_4E55, scenario, &[&plugin])?;
    let mut boundary_ms = Vec::with_capacity(SAMPLES);
    let mut journal_bytes = Vec::with_capacity(SAMPLES);
    for index in 0..SAMPLES {
        let at = canwu.time();
        let (_, root) = resource_state(&canwu)?.ok_or("the resource root is missing")?;
        enqueue_resource_allocation(
            &mut canwu,
            at,
            &requester,
            &ResourceAllocationRequestV1 {
                operation_key: operation_key("boundary", index)?,
                expected_state_revision: root.state_revision,
                at,
                candidate_limit: 1,
            },
        )?;
        let cursor = canwu.evidence_cursor()?;
        let started = Instant::now();
        canwu.settle_boundary(BoundaryRequest::at(at))?;
        boundary_ms.push(milliseconds(started));
        journal_bytes.push(serde_json::to_vec(&canwu.journal_segment_since(cursor)?)?.len());
    }
    let (_, root) = resource_state(&canwu)?.ok_or("the resource root is missing")?;
    if root.outcomes.len() != backlog + SAMPLES {
        return Err("a sampled boundary did not settle its operation".into());
    }
    boundary_ms.sort_by(f64::total_cmp);
    journal_bytes.sort_unstable();
    Ok(json!({
        "hot_terminal_records": backlog,
        "resource_root_bytes": resource_root_bytes,
        "boundary_ms": boundary_ms[SAMPLES / 2],
        "journal_bytes_per_boundary": journal_bytes[SAMPLES / 2],
        "state_operation_ms": state_operation_ms,
    }))
}

// ---------------------------------------------------------------------------
// The archive horizon (§11 test 26)
// ---------------------------------------------------------------------------

/// CM's STOP line: horizon steps a month above this trip it.
const CM_STOP_STEPS: u64 = 14;
/// Horizon steps a month at the stated limit: 30 boundaries less two
/// ordinary commits.
const LIMIT_STEPS: u64 = 28;
/// A measured limit under this share of the stated one goes to CM Design.
const LIMIT_SHARE: f64 = 0.9;
/// With the suggested budget, a step within its byte limits over this goes
/// to CM Design.
const STEP_LINE_MS: f64 = 100.0;
/// One carried record per 30 KB source blob: 27 records of about 1.1 KB.
const SCATTERED_30KB: u64 = 27;
/// One carried record per 280 KB source blob: 256 records.
const SCATTERED_280KB: u64 = 256;
const MONTH: i64 = host::DAYS_A_MONTH;

/// One horizon case.
#[derive(Clone)]
struct HorizonCase {
    group: &'static str,
    name: String,
    config: HostConfig,
    /// The filter in force is raised to this many keys after the first
    /// moving cut, by a restore.
    filter_keys: Option<u64>,
    /// Steady advances to measure.
    measure: usize,
    /// Months the case may run in all.
    max_months: i64,
    /// Whether CM's STOP line applies.
    stop_line: bool,
    /// A printed stress row outside CM's plan (CM Design, 2026-12-17): its
    /// steps by kind are printed and only a missed month is a STOP.
    stress: bool,
    /// The stated limit `K` of §5, when the case runs at it.
    stated_limit: Option<u64>,
}

fn budget_label(budget: ResourceArchiveStepBudgetV1) -> &'static str {
    if budget == ResourceArchiveStepBudgetV1::suggested() {
        "suggested"
    } else {
        "no_byte_limits"
    }
}

/// `C` a month for a carry of `ratio` times the leaving records.
fn carry_of(records: u64, ratio: f64) -> u64 {
    (records as f64 * ratio).round() as u64
}

fn monthly(
    group: &'static str,
    mix: Mix,
    records: u64,
    carry: Carry,
    budget: ResourceArchiveStepBudgetV1,
    ordinary: u32,
) -> HorizonCase {
    let mut config = HostConfig::monthly(mix, records, budget);
    config.ordinary = Ordinary::PerMonth(ordinary);
    config.carry = carry;
    // A long carry builds up over about three cycles of H + 1 months.
    let ramp = if carry.target > records { 30 } else { 0 };
    HorizonCase {
        group,
        name: format!(
            "{group}:{}:N={records}:C={}:stride={}:{}",
            mix.label(),
            carry.target,
            carry.stride,
            budget_label(budget)
        ),
        config,
        filter_keys: Some(1_000_000),
        measure: 2,
        max_months: 6 + 4 + ramp + 2,
        stop_line: false,
        stress: false,
        stated_limit: None,
    }
}

fn dense(target: u64) -> Carry {
    Carry { target, stride: 1 }
}

fn scattered(target: u64, stride: u64) -> Carry {
    Carry { target, stride }
}

/// The cells of §5's limit table: (mix, carry ratio, stated `K` with two
/// ordinary commits). Half outcomes have `N` = 2`K`, all outcomes `N` = `K`.
const LIMIT_CELLS: [(Mix, f64, u64); 6] = [
    (Mix::Half, 0.0, 11_600),
    (Mix::Half, 1.0, 6_400),
    (Mix::Half, 3.5, 3_000),
    (Mix::All, 0.0, 13_300),
    (Mix::All, 1.0, 9_000),
    (Mix::All, 3.5, 5_150),
];

fn records_for_keys(mix: Mix, keys: u64) -> u64 {
    match mix {
        Mix::Half => 2 * keys,
        Mix::All => keys,
    }
}

fn limit_case(mix: Mix, ratio: f64, keys: u64, stride: u64) -> HorizonCase {
    let records = records_for_keys(mix, keys);
    let mut case = monthly(
        "limit",
        mix,
        records,
        Carry {
            target: carry_of(records, ratio),
            stride,
        },
        ResourceArchiveStepBudgetV1::suggested(),
        2,
    );
    case.stated_limit = Some(keys);
    case
}

#[allow(clippy::too_many_lines)]
fn horizon_cases(preset: &str) -> Vec<HorizonCase> {
    let suggested = ResourceArchiveStepBudgetV1::suggested();
    let unlimited = ResourceArchiveStepBudgetV1::default();
    if preset == "smoke" {
        let mut case = monthly("smoke", Mix::All, 300, dense(100), suggested, 1);
        case.config.min_age_days = MONTH;
        case.filter_keys = None;
        case.measure = 1;
        case.max_months = 8;
        return vec![case];
    }
    let mut cases = Vec::new();
    // Carry chunks: one month's window (H of a month), no raised filter.
    for budget in [suggested, unlimited] {
        for target in [1_024, 2_048] {
            let mut case = monthly("carry", Mix::All, 2_400, dense(target), budget, 1);
            case.config.min_age_days = MONTH;
            case.filter_keys = None;
            case.measure = 1;
            case.max_months = 8;
            case.name = format!(
                "carry:dense:256-record-blobs:C={target}:{}",
                budget_label(budget)
            );
            cases.push(case);

            // 30 KB blobs: an ordinary commit of about 27 records in every
            // slot but the day's first, 10 slots a day.
            let mut case = monthly(
                "carry",
                Mix::All,
                8_100,
                scattered(target, SCATTERED_30KB),
                budget,
                1,
            );
            case.config.min_age_days = MONTH;
            case.config.ordinary = Ordinary::EverySlot;
            case.config.slots_per_day = 10;
            case.filter_keys = None;
            case.measure = 1;
            case.max_months = 8;
            case.name = format!(
                "carry:scattered:30KB-blobs:C={target}:{}",
                budget_label(budget)
            );
            cases.push(case);

            let mut case = monthly(
                "carry",
                Mix::All,
                2_400,
                scattered(target, SCATTERED_280KB),
                budget,
                1,
            );
            case.config.min_age_days = MONTH;
            case.filter_keys = None;
            case.measure = 1;
            case.max_months = 8;
            case.name = format!(
                "carry:scattered:280KB-blobs:C={target}:{}",
                budget_label(budget)
            );
            cases.push(case);
        }
    }
    // Scale A: 2,000 leaving records and about 1,000 filter keys a month.
    for budget in [suggested, unlimited] {
        for target in [1_000, 2_000, 7_000] {
            cases.push(monthly(
                "scale-a",
                Mix::Half,
                2_000,
                dense(target),
                budget,
                1,
            ));
            cases.push(monthly(
                "scale-a",
                Mix::Half,
                2_000,
                scattered(target, SCATTERED_30KB),
                budget,
                1,
            ));
        }
    }
    // §5's limit table at its stated figures, dense and scattered carries.
    for (mix, ratio, keys) in LIMIT_CELLS {
        cases.push(limit_case(mix, ratio, keys, 1));
        if ratio > 0.0 {
            cases.push(limit_case(mix, ratio, keys, SCATTERED_30KB));
        }
    }
    // CM's measured rate and three times it, both outcome shares, against
    // CM's STOP line. CM's plan is three times the rate with a carry of at
    // most `N` (CM Design, 2026-12-17): the carry of 3.5`N` at three times
    // the rate is a printed stress row.
    for (group, records) in [("cm", 800), ("cm3", 2_400)] {
        for mix in [Mix::Half, Mix::All] {
            for ratio in [0.0, 1.0, 3.5] {
                let mut case = monthly(
                    group,
                    mix,
                    records,
                    dense(carry_of(records, ratio)),
                    suggested,
                    1,
                );
                case.stress = group == "cm3" && ratio > 1.0;
                case.stop_line = !case.stress;
                cases.push(case);
            }
        }
    }
    // A six-month pause in advances, then the catch-up.
    for budget in [suggested, unlimited] {
        let mut case = monthly("pause", Mix::Half, 2_000, dense(2_000), budget, 1);
        case.config.pause = Some((10, 6));
        case.measure = usize::MAX;
        case.max_months = 10 + 6 + 4;
        cases.push(case);
    }
    cases
}

/// Moving advances that count: opened in `from_month` or later (the month
/// the filter was raised), from the second that moved the cut, with the
/// carry at 95 % of its target.
fn steady(host: &Host, from_month: i64) -> Vec<&AdvanceRecord> {
    let target = host.config.carry.target;
    host.moving_advances()
        .skip(1)
        .filter(|advance| advance.month >= from_month)
        .filter(|advance| target == 0 || advance.carried * 100 >= target * 95)
        .collect()
}

/// Runs one horizon case and reports it.
#[allow(clippy::too_many_lines)]
fn horizon_case(case: &HorizonCase, request_digest: &str) -> HostResult<Value> {
    let started = Instant::now();
    let mut host = Host::new(case.config)?;
    let mut from_month = 0;
    let mut filter = None;
    if let Some(keys) = case.filter_keys {
        // The first moving cut, its pass ended and no advance open: then
        // raise the filter by a restore.
        let first = case.config.min_age_days / MONTH + 8;
        let reached = host.run_until(first, |host| {
            host.moving_advances()
                .any(|advance| advance.pass_end_day.is_some())
                && host
                    .horizon()
                    .ok()
                    .flatten()
                    .is_some_and(|horizon| horizon.advance.is_none())
        })?;
        if !reached {
            return Err(format!("{}: no moving cut within {first} months", case.name).into());
        }
        let state = host.state()?;
        let horizon = state
            .archive_horizon
            .clone()
            .ok_or("the run has no horizon state")?;
        let raised = host::inflate_filter(
            &host.store,
            horizon.filter_root.clone(),
            horizon.filter_count,
            keys,
            request_digest,
        )?;
        host.restore(host::with_filter(state, raised.root.clone(), raised.count)?)?;
        from_month = host.month();
        filter = Some(json!({
            "keys": raised.count,
            "raised_at_month": from_month,
            "build_ms": raised.build_ms,
        }));
    }
    let measure = case.measure;
    let carry_reached = if measure == usize::MAX {
        host.run_months(case.max_months - host.month())?;
        true
    } else {
        host.run_until(case.max_months - host.month(), |host| {
            steady(host, from_month).len() >= measure
        })?
    };
    let mut measured: Vec<&AdvanceRecord> = if measure == usize::MAX {
        host.advances.iter().collect()
    } else if carry_reached {
        steady(&host, from_month)
            .into_iter()
            .take(measure)
            .collect()
    } else {
        // The carry never reached its target: the last finished moving
        // advances, flagged.
        let moving: Vec<_> = host
            .moving_advances()
            .filter(|advance| advance.month >= from_month)
            .collect();
        moving[moving.len().saturating_sub(measure.max(1))..].to_vec()
    };
    measured.retain(|advance| advance.finished() || measure == usize::MAX);
    let headline = measured
        .iter()
        .filter(|advance| advance.finished())
        .max_by_key(|advance| advance.horizon_steps());
    let all_fit = measured
        .iter()
        .filter(|advance| advance.finished())
        .all(|advance| advance.fits_month());
    let suggested = case.config.budget == ResourceArchiveStepBudgetV1::suggested();
    let mut lines = Vec::new();
    if let Some(advance) = headline
        && case.stop_line
        && advance.horizon_steps() > CM_STOP_STEPS
    {
        lines.push(format!(
            "CM STOP: {} horizon steps a month measured, over {CM_STOP_STEPS}",
            advance.horizon_steps()
        ));
    }
    // On CM's cells, in its plan or a stress row, a month the advance and
    // its prune pass do not finish is a STOP (CM Design, 2026-12-17).
    // An advance that never finished, of a month the run has passed, missed
    // its month worst of all; a cell whose carry never reached its target
    // was not measured at all.
    if case.stop_line || case.stress {
        for advance in measured.iter().filter(|advance| advance.finished()) {
            if !advance.fits_month() {
                lines.push(format!(
                    "CM STOP: the advance of month {} and its prune pass did not end before the month-end save",
                    advance.month
                ));
            }
        }
        for advance in host.advances.iter().filter(|advance| {
            advance.month >= from_month && advance.month < host.month() && !advance.finished()
        }) {
            lines.push(format!(
                "CM STOP: the advance of month {} did not finish within its month",
                advance.month
            ));
        }
        if !carry_reached {
            lines.push(
                "CM STOP: the carry did not reach 95 % of its target, so the cell was not measured"
                    .to_owned(),
            );
        }
    }
    if case.stress {
        for advance in measured.iter().filter(|advance| advance.finished()) {
            eprintln!(
                "  stress row, month {}: {} horizon steps by kind {}",
                advance.month,
                advance.horizon_steps(),
                advance.steps_by_kind()
            );
        }
    }
    for advance in &measured {
        for step in advance.steps.iter().filter(|step| step.applied) {
            eprintln!(
                "  step day {}: {:.1} ms{}; read est {} / measured {} B; written est {} / measured {} B",
                step.day,
                step.enqueue_ms,
                if step.forced { ", forced" } else { "" },
                step.estimated_read_bytes,
                step.enqueue_read_bytes,
                step.estimated_write_bytes,
                step.enqueue_written_bytes,
            );
            eprintln!(
                "    read back est {} / measured {} B; written by kind {:?}; read back by kind {:?}",
                step.estimated_read_back_bytes,
                step.by_kind.read_back.values().sum::<u64>(),
                step.by_kind.written,
                step.by_kind.read_back,
            );
            eprintln!(
                "    turned down: {} B, {}",
                step.declined_read_bytes,
                step.declined_unit.as_deref().unwrap_or("none"),
            );
            if let Some(split) = step.read_split {
                eprintln!(
                    "    enqueue read over the limit: charged {} B, declined {} B, other {} B",
                    split.charged, split.declined, split.other,
                );
            }
        }
    }
    // An enqueue read past the read limit by more than the prepare's charge
    // and its declined unit: a finding for CM Design (CM Design,
    // 2026-12-18).
    for advance in &measured {
        for step in advance.steps.iter().filter(|step| step.applied) {
            if let Some(split) = step.read_split.filter(|split| split.other > 0) {
                lines.push(format!(
                    "to CM Design (finding): the enqueue on day {} read {} B past the limit \
                     beyond its charge and its declined unit (charged {} B, declined {} B)",
                    step.day, split.other, split.charged, split.declined
                ));
            }
        }
    }
    if suggested {
        for advance in &measured {
            for step in &advance.steps {
                if step.applied && step.enqueue_ms > STEP_LINE_MS {
                    lines.push(format!(
                        "to CM Design: a {}step on day {} took {:.1} ms, over {STEP_LINE_MS} ms",
                        if step.forced { "forced " } else { "" },
                        step.day,
                        step.enqueue_ms
                    ));
                }
            }
        }
    }
    let mut notes = Vec::new();
    if !carry_reached {
        notes
            .push("the carry did not reach 95 % of its target within the case's months".to_owned());
    }
    if host.refusals > 0 {
        notes.push(format!("{} horizon steps were refused", host.refusals));
    }
    for advance in &measured {
        if advance.finished() && !advance.fits_month() {
            notes.push(format!(
                "the advance of month {} and its prune pass did not end before the month-end save",
                advance.month
            ));
        }
    }
    if let (Some(advance), Some(stated)) = (headline, case.stated_limit)
        && advance.horizon_steps() > LIMIT_STEPS
    {
        notes.push(format!(
            "{} steps at the stated limit {stated} (over {LIMIT_STEPS}); the measured limit is the trigger, not this run (N33)",
            advance.horizon_steps()
        ));
    }
    Ok(json!({
        "group": case.group,
        "name": case.name,
        "config": case.config.describe(),
        "filter": filter,
        "stated_limit_keys": case.stated_limit,
        "carry_reached_target": carry_reached,
        "headline": headline.map(|advance| json!({
            "horizon_steps_a_month_measured": advance.horizon_steps(),
            "horizon_steps_a_month_formula": advance.formula(),
            "measured_minus_formula": advance.horizon_steps() as f64 - advance.formula(),
            "archive_boundaries_a_month": advance.horizon_steps() + advance.ordinary_commits,
            "fits_its_month": advance.fits_month(),
            "all_measured_fit_their_month": all_fit,
            "boundaries_a_month": MONTH,
            "carried_C": advance.carried,
            "filter_keys_K": advance.filter_keys,
            "leaving_records_N": advance.leaving,
            "cm_stop_line": if case.stop_line { Some(CM_STOP_STEPS) } else { None },
            "stress_row": case.stress,
            "steps_by_kind": advance.steps_by_kind(),
            "horizon_prepare_ms": advance.horizon_ms().0,
            "horizon_enqueue_ms": advance.horizon_ms().1,
        })),
        "measured_advances": measured
            .iter()
            .map(|advance| advance.report(true))
            .collect::<Vec<_>>(),
        "all_advances": host
            .advances
            .iter()
            .map(|advance| advance.report(false))
            .collect::<Vec<_>>(),
        "months": host.months_report(),
        "to_cm_design_or_stop": lines,
        "notes": notes,
        "wall_seconds": started.elapsed().as_secs_f64(),
    }))
}

/// The measured limit of one cell of §5's limit table: the largest `K`
/// among the stated figure's 70-120 % whose measured horizon steps a month
/// stay within 28, with two ordinary commits a month.
fn limit_search(mix: Mix, ratio: f64, stated: u64, request_digest: &str) -> HostResult<Value> {
    let mut tried = Vec::new();
    let mut measured_limit = None;
    for percent in [70_u64, 80, 90, 100, 110, 120] {
        let keys = stated * percent / 100;
        eprintln!("limit search: {} C={ratio}N K={keys}", mix.label());
        let case = limit_case(mix, ratio, keys, 1);
        let report = horizon_case(&case, request_digest)?;
        let steps = report["headline"]["horizon_steps_a_month_measured"].as_u64();
        let fits = report["headline"]["all_measured_fit_their_month"].as_bool();
        // Within the limit: at most 28 steps, and the advance with its pass
        // ended inside its month.
        let within = steps.is_some_and(|steps| steps <= LIMIT_STEPS) && fits == Some(true);
        tried.push(json!({
            "keys_K": keys,
            "percent_of_stated": percent,
            "horizon_steps_a_month_measured": steps,
            "horizon_steps_a_month_formula": report["headline"]["horizon_steps_a_month_formula"],
            "measured_K": report["headline"]["filter_keys_K"],
            "measured_N": report["headline"]["leaving_records_N"],
            "measured_C": report["headline"]["carried_C"],
            "fits_its_month": fits,
            "within_28": within,
        }));
        if within {
            measured_limit = Some(keys);
        } else {
            break;
        }
    }
    let to_cm_design =
        measured_limit.is_none_or(|keys| (keys as f64) < LIMIT_SHARE * stated as f64);
    Ok(json!({
        "mix": mix.label(),
        "carry_ratio": ratio,
        "stated_limit_K": stated,
        "measured_limit_K": measured_limit,
        "measured_over_stated": measured_limit.map(|keys| keys as f64 / stated as f64),
        "to_cm_design": to_cm_design,
        "cm_design_line": format!("measured limit under {:.0} % of the stated figure", LIMIT_SHARE * 100.0),
        "tried": tried,
    }))
}

fn horizon_report(
    preset: &str,
    groups: Option<&[String]>,
    all_cells: bool,
    request_digest: &str,
) -> HostResult<Value> {
    let wanted =
        |group: &str| groups.is_none_or(|groups| groups.iter().any(|wanted| wanted == group));
    let mut cases = Vec::new();
    for case in horizon_cases(preset) {
        if !wanted(case.group) {
            continue;
        }
        eprintln!("horizon case: {}", case.name);
        cases.push(horizon_case(&case, request_digest)?);
    }
    let mut searches = Vec::new();
    if preset != "smoke" && wanted("search") {
        for (mix, ratio, stated) in LIMIT_CELLS {
            // The headline cells by default: the stated limit (half
            // outcomes, carries of 3.5 N) and the little-carry one.
            let headline = mix == Mix::Half && (ratio == 3.5 || ratio == 0.0);
            if all_cells || headline {
                searches.push(limit_search(mix, ratio, stated, request_digest)?);
            }
        }
    }
    Ok(json!({
        "formula": "horizon steps a month ≈ ⌈C/1,024⌉ + K/570 + N/3,000 + 1 (an upper estimate, N33)",
        "lines": {
            "cm_stop_steps_a_month": CM_STOP_STEPS,
            "limit_steps_a_month": LIMIT_STEPS,
            "limit_share_to_cm_design": LIMIT_SHARE,
            "step_ms_to_cm_design": STEP_LINE_MS,
        },
        "cases": cases,
        "limit_searches": searches,
    }))
}

struct Options {
    preset: String,
    machine: String,
    recorded_on: String,
    output: Option<PathBuf>,
    horizon_groups: Option<Vec<String>>,
    all_limit_cells: bool,
}

fn options() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        preset: "smoke".to_owned(),
        machine: "local-machine".to_owned(),
        recorded_on: "unspecified".to_owned(),
        output: None,
        horizon_groups: None,
        all_limit_cells: false,
    };
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| arguments.next().ok_or(format!("{name} requires a value"));
        match argument.as_str() {
            "--preset" => options.preset = value("--preset")?,
            "--machine" => options.machine = value("--machine")?,
            "--recorded-on" => options.recorded_on = value("--recorded-on")?,
            "--output" => options.output = Some(PathBuf::from(value("--output")?)),
            "--horizon-groups" => {
                options.horizon_groups = Some(
                    value("--horizon-groups")?
                        .split(',')
                        .map(str::to_owned)
                        .collect(),
                );
            }
            "--all-limit-cells" => options.all_limit_cells = true,
            "--help" | "-h" => {
                println!(
                    "Canwu resource archive profile\n\n\
                     --preset smoke|full|horizon   horizon: only the archive horizon cases\n\
                     --horizon-groups carry,scale-a,limit,cm,cm3,pause,search\n\
                     --all-limit-cells             search every cell of the limit table\n\
                     --machine LABEL --recorded-on DATE --output PATH"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unsupported argument: {other}").into()),
        }
    }
    Ok(options)
}

fn command_output(program: &str, arguments: &[&str]) -> String {
    Command::new(program)
        .args(arguments)
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// BLAKE3 over the measured sources: the resource extension and this file.
fn source_content_hash() -> String {
    let root = PathBuf::from(command_output("git", &["rev-parse", "--show-toplevel"]));
    let mut files = vec![
        root.join("benchmarks/performance-harness/src/bin/resource-archive-profile.rs"),
        root.join("benchmarks/performance-harness/src/resource_horizon_host.rs"),
    ];
    if let Ok(entries) = fs::read_dir(root.join("crates/extensions/canwu-resource/src")) {
        files.extend(entries.flatten().map(|entry| entry.path()));
    }
    files.sort();
    let mut hasher = blake3::Hasher::new();
    for path in files {
        if let Ok(relative) = path.strip_prefix(&root)
            && let Ok(bytes) = fs::read(&path)
        {
            hasher.update(relative.to_string_lossy().replace('\\', "/").as_bytes());
            hasher.update(&[0]);
            hasher.update(&bytes);
            hasher.update(&[0]);
        }
    }
    hasher.finalize().to_hex().to_string()
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = options()?;
    // (commits, records per commit, run the restore audit)
    let (archives, backlogs): (&[(usize, usize, bool)], &[usize]) = match options.preset.as_str() {
        "smoke" => (
            &[
                (37, 27, true),
                (4, 256, true),
                (100, 1, true),
                (2_049, 1, true),
            ],
            &[0, 256, 1_024],
        ),
        "full" | "horizon" => (
            &[
                (37, 27, true),
                (370, 27, true),
                (3_704, 27, true),
                (4, 256, true),
                (39, 256, true),
                (391, 256, true),
                (3_907, 256, true),
                (100, 1, true),
                (1_000, 1, true),
                (2_048, 1, true),
                (2_049, 1, true),
                (10_000, 1, true),
                (120_000, 1, true),
                (25, 4_096, true),
            ],
            &[0, 256, 1_024, 2_048, 4_000],
        ),
        other => return Err(format!("unsupported preset: {other}").into()),
    };
    let template = template()?;
    let horizon_only = options.preset == "horizon";
    let (archives, backlogs): (&[(usize, usize, bool)], &[usize]) = if horizon_only {
        (&[], &[])
    } else {
        (archives, backlogs)
    };
    let mut archive_cases = Vec::with_capacity(archives.len());
    for (commits, per_commit, audit) in archives {
        eprintln!("archive case: {commits} commits of {per_commit}");
        archive_cases.push(archive_case(&template, *commits, *per_commit, *audit)?);
    }
    let mut backlog_cases = Vec::with_capacity(backlogs.len());
    for backlog in backlogs {
        eprintln!("backlog case: {backlog} hot terminal records");
        backlog_cases.push(backlog_case(&template, *backlog)?);
    }
    let horizon = horizon_report(
        &options.preset,
        options.horizon_groups.as_deref(),
        options.all_limit_cells,
        &template.request_digest,
    )?;
    let report = json!({
        "benchmark": "resource-archive-profile",
        "preset": options.preset,
        "machine": options.machine,
        "recorded_on": options.recorded_on,
        "source": {
            "git_commit": command_output("git", &["rev-parse", "HEAD"]),
            "git_dirty": !command_output("git", &["status", "--porcelain"]).is_empty(),
            "content_hash": source_content_hash(),
            "rustc": command_output("rustc", &["-vV"]),
        },
        "archive_cases": archive_cases,
        "backlog_cases": backlog_cases,
        "horizon": horizon,
    });
    let text = serde_json::to_string_pretty(&report)?;
    match options.output {
        Some(path) => fs::write(path, text)?,
        None => println!("{text}"),
    }
    Ok(())
}
