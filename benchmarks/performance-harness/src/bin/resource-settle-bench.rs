//! G-142 benchmark: one boundary of N allocation passes, each a fresh
//! operation key with `candidate_limit: 1`, all due at the same instant.
//!
//! It times `settle_boundary` on a fresh fork of a prepared run, and the
//! resource plugin's lifecycle handler inside it (the kernel's boundary
//! profile), for two arms:
//!
//! - **rejected:** every pass comes from a requester that owns no demand, so
//!   each records a rejected outcome;
//! - **accepted:** pass `i` comes from requester `i`, which owns one open
//!   `Pooled` demand of 1 that a stock account covers, and names the state
//!   revision it settles at, so each is applied. `--demands per-pass` gives
//!   the root one demand per pass (D = N); `--demands fixed:<n>` gives it
//!   `n` demands whatever N is (N must not exceed `n`).
//!
//! A third arm runs only when asked for (`--arm refused`): one accepted pass
//! on a root of N demands whose byte cap leaves no room for it, so the
//! boundary changes nothing. It is the boundary that compares its tally and
//! its byte count without having changed the root (G-147).
//!
//! With `--history archive` (the default), the rejected arm settles on a
//! root with archive history, as the boundary arm of the G-140 owed
//! measurements (`resource-owed-profile`) did, on which CM Design based its
//! rejected-arm targets: the horizon host (`resource_horizon_host.rs`)
//! drives a run of one-month `H` and 600 rejected operations a month until
//! a cut has moved and its prune pass has ended, and the arm settles on that
//! root with an empty filter, so each pass's key lookup reads the archive
//! window. That drive takes a while before the first sample. With
//! `--history none`, and always for the accepted arm, the root has no
//! archive history (`"archive_history": false` in the report), and its
//! figures do not compare with those targets.
//!
//! Apart from the fallback count below, the bin uses only public API that
//! the 0.32.0 release has, and the horizon host of its tree, so it builds
//! against 0.32.0 and later engines:
//! the integrator runs it before and after the G-142 change. Every sample
//! records its UTC start and end (millisecond precision), and the report
//! warns when an arm did not settle every pass as it should (every pass of
//! the rejected arm rejected, every pass of the accepted arm applied).
//!
//! Each sample also reports its run's G-142 settlement fallbacks
//! (`"fallbacks"`, per sample and summed per size), which a quiet bench
//! keeps at zero. Beside them it reports the run's G-145 reservation tally
//! mismatches (`"tally_mismatches"`, per sample and summed per size), which
//! a quiet bench keeps at zero as well. Either count above zero is a stop:
//! the bin warns, and fails after its report. A requester index mismatch
//! (G-146) has no count of its own here: each one also falls back, so zero
//! fallbacks means zero index mismatches. Every line of the tally count
//! is marked `g145-strip`. To build the bin against 0.33.0, which has no
//! tally, delete those lines (`sed /g145-strip/d`); against 0.32.0, which
//! has neither count, delete every line that contains `fallbacks` as well
//! (`sed '/fallbacks\|g145-strip/d'`).
//!
//! Each sample also times one copy of the live root the boundary left
//! (`"root_copy"`, `ResourceState::clone`; G-144, CM Design's `<CMD-2>`
//! answer): the copy that a production output batch takes once per batch,
//! and that the demand expiry sweep takes once per sweep. Neither is taken
//! once per operation; the figure says what each costs at that root size.
//!
//! Run it in release mode: `cargo run --release --bin resource-settle-bench
//! -- [--sizes 256,512,2048] [--samples N] [--arm rejected|accepted|both]
//! [--demands per-pass|fixed:<n>] [--history archive|none] [--output PATH]`.

#[path = "../resource_horizon_host.rs"]
#[allow(dead_code)]
mod host;

use canwu_api::{
    BoundaryProfile, BoundaryRequest, Canwu, EntityRef, KnowledgeHolderRef, PersonId, Scenario,
    SimDuration, SimTime, SimulationPlugin,
};
use canwu_resource::{
    CompletionCapacityPartitionV1, DemandStatus, PartialFulfillmentPolicy, ResourceAccount,
    ResourceAccountId, ResourceAllocationRequestV1, ResourceArchiveStepBudgetV1,
    ResourceDefinitionId, ResourceDefinitionRevision, ResourceDefinitionRevisionId, ResourceDemand,
    ResourceDemandId, ResourceDemandSourcePolicyV1, ResourceLimitsV1, ResourceOperationKey,
    ResourceOperationStatus, ResourcePlugin, ResourceQualityId, ResourceRevision, ResourceScopeId,
    ResourceState, ResourceTieBreakKey, ResourceUnitRevision, ResourceUnitRevisionId,
    RunBudgetRevisionV1, enqueue_resource_allocation, resource_state,
};
use host::{Host, HostConfig, Mix, pass_requester, run_from_state, with_filter};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

type BenchResult<T> = Result<T, Box<dyn std::error::Error>>;

const SEED: u64 = 142;
const CUSTODIAN: u64 = 1;
/// The requester of every rejected pass; it owns no demand.
const PASS_REQUESTER: u64 = 2;
/// The first person id of the accepted passes' requesters.
const ACCEPTED_REQUESTER_BASE: u64 = 1_000;
const STOCK: u64 = 1_000_000;
const MINUTES_A_DAY: i64 = 24 * 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Arm {
    Rejected,
    Accepted,
    /// One pass refused at the byte cap, on a root of the size's demands.
    Refused,
}

impl Arm {
    fn label(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::Accepted => "accepted",
            Self::Refused => "refused",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Demands {
    PerPass,
    Fixed(usize),
}

impl Demands {
    fn label(self) -> String {
        match self {
            Self::PerPass => "per-pass".to_owned(),
            Self::Fixed(count) => format!("fixed:{count}"),
        }
    }
}

/// The history of the rejected arm's root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum History {
    /// The horizon host's root after a moved cut (the targets' basis).
    Archive,
    /// A fresh root with no archive.
    None,
}

impl History {
    fn label(self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::None => "none",
        }
    }
}

struct Options {
    sizes: Vec<usize>,
    samples: usize,
    arms: Vec<Arm>,
    demands: Demands,
    history: History,
    output: Option<String>,
}

fn options() -> BenchResult<Options> {
    let mut options = Options {
        sizes: vec![256, 512, 2_048],
        samples: 5,
        arms: vec![Arm::Rejected, Arm::Accepted],
        demands: Demands::PerPass,
        history: History::Archive,
        output: None,
    };
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--sizes" => {
                options.sizes = value()?
                    .split(',')
                    .map(|size| size.trim().parse::<usize>())
                    .collect::<Result<_, _>>()?;
            }
            "--samples" => options.samples = value()?.parse()?,
            "--arm" => {
                options.arms = match value()?.as_str() {
                    "rejected" => vec![Arm::Rejected],
                    "accepted" => vec![Arm::Accepted],
                    "refused" => vec![Arm::Refused],
                    "both" => vec![Arm::Rejected, Arm::Accepted],
                    other => return Err(format!("unsupported arm: {other}").into()),
                };
            }
            "--demands" => {
                let text = value()?;
                options.demands = match text.as_str() {
                    "per-pass" => Demands::PerPass,
                    other => match other.strip_prefix("fixed:") {
                        Some(count) => Demands::Fixed(count.parse()?),
                        None => return Err(format!("unsupported demands: {other}").into()),
                    },
                };
            }
            "--history" => {
                options.history = match value()?.as_str() {
                    "archive" => History::Archive,
                    "none" => History::None,
                    other => return Err(format!("unsupported history: {other}").into()),
                };
            }
            "--output" => options.output = Some(value()?),
            other => return Err(format!("unsupported flag: {other}").into()),
        }
    }
    if options.sizes.is_empty() || options.sizes.contains(&0) || options.samples == 0 {
        return Err("sizes and samples must be positive".into());
    }
    if let Demands::Fixed(count) = options.demands
        && options.arms.contains(&Arm::Accepted)
        && options.sizes.iter().any(|&size| size > count)
    {
        return Err(format!("--demands fixed:{count} needs every size at most {count}").into());
    }
    Ok(options)
}

// ---------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The UTC wall-clock time, ISO 8601 with milliseconds.
fn utc_now() -> String {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = i64::try_from(since.as_secs()).unwrap_or(i64::MAX);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600,
        of_day % 3_600 / 60,
        of_day % 60,
        since.subsec_millis()
    )
}

fn milliseconds(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

fn sorted(values: &[f64]) -> Vec<f64> {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    values
}

fn median(values: &[f64]) -> Option<f64> {
    let values = sorted(values);
    values.get(values.len() / 2).copied()
}

fn spread(values: &[f64]) -> Value {
    let ordered = sorted(values);
    json!({
        "samples": values.len(),
        "median_ms": median(values),
        "min_ms": ordered.first(),
        "max_ms": ordered.last(),
        "all_ms": values,
    })
}

// ---------------------------------------------------------------------------
// The root
// ---------------------------------------------------------------------------

fn person(id: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(id))
}

fn accepted_requester(index: usize) -> KnowledgeHolderRef {
    person(ACCEPTED_REQUESTER_BASE + index as u64)
}

fn unit() -> BenchResult<ResourceUnitRevisionId> {
    Ok(ResourceUnitRevisionId::new("bench:unit:measure:v1")?)
}

fn resource() -> BenchResult<ResourceDefinitionRevisionId> {
    Ok(ResourceDefinitionRevisionId::new(
        "bench:resource:stock:v1",
    )?)
}

/// A root with the budgets raised to their hard maxima, a run budget, a
/// unit, a definition, and a stock account of the custodian.
fn opening_state() -> BenchResult<ResourceState> {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES;
    limits.max_archive_maintenance_receipts = ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES;
    limits.max_operation_outcomes = ResourceLimitsV1::MAX_OPERATION_OUTCOMES;
    limits.max_state_bytes = ResourceLimitsV1::MAX_AUTHORITATIVE_STATE_BYTES;
    let active = ResourceLimitsV1::HARD_ACTIVE_PER_SHARD * ResourceLimitsV1::MAX_SHARDS;
    limits.max_demands = active;
    limits.max_due_entries = active;
    limits.max_dirty_demands = ResourceLimitsV1::MAX_ALLOCATION_CANDIDATES;
    limits.validate()?;
    let mut state = ResourceState::empty(limits)?;
    state.install_run_budget(
        RunBudgetRevisionV1 {
            revision: ResourceRevision::INITIAL,
            total_completion_units: 1_000_000,
            shared_pending_slots: 4,
            partitions: vec![CompletionCapacityPartitionV1 {
                authority: person(CUSTODIAN),
                operation_namespace: "bench.resource".to_owned(),
                guaranteed_units: 400_000,
                reserved_pending_slots: 8,
                maximum_burst_units: 100_000,
                request_token_capacity: 16,
                request_token_refill_minutes: 1,
                reacquire_cooldown_minutes: 1,
                root_acquisition_cap_per_sim_time: 4,
                guaranteed_max_wait_boundaries: 4,
            }],
            semantic_digest: String::new(),
        }
        .seal()?,
    )?;
    state.install_unit(ResourceUnitRevision {
        id: unit()?,
        revision: ResourceRevision::INITIAL,
        symbol: "u".to_owned(),
        scale_numerator: 1,
        scale_denominator: 1,
        semantic_digest: "0".repeat(64),
    })?;
    state.install_definition(ResourceDefinitionRevision {
        id: resource()?,
        resource: ResourceDefinitionId::new("bench:resource:stock")?,
        revision: ResourceRevision::INITIAL,
        canonical_unit: unit()?,
        quality: ResourceQualityId::new("bench:quality:standard")?,
        scope: ResourceScopeId::new("bench:scope:market")?,
        effective_from: SimTime::EPOCH,
        effective_until: None,
        process_suitability: BTreeSet::new(),
        semantic_digest: "1".repeat(64),
    })?;
    state.install_opening_account(ResourceAccount {
        id: ResourceAccountId::new("bench:account:stock")?,
        revision: ResourceRevision::INITIAL,
        custodian: person(CUSTODIAN),
        resource_revision: resource()?,
        unit_revision: unit()?,
        balance: STOCK,
        capacity: None,
        protected_floor_policy: None,
        closed: false,
        place_scope: None,
    })?;
    Ok(state)
}

/// `state` with `count` open `Pooled` demands of 1, due already and
/// expiring ten years on, one for each requester `accepted_requester(0..count)`.
fn with_demands(mut state: ResourceState, count: usize) -> BenchResult<ResourceState> {
    let expires_at = SimTime::EPOCH + SimDuration::minutes(10 * 365 * MINUTES_A_DAY);
    for index in 0..count {
        state.install_demand(ResourceDemand {
            id: ResourceDemandId::new(format!("bench:demand:{index}"))?,
            revision: ResourceRevision::INITIAL,
            requester: accepted_requester(index),
            source_policy: ResourceDemandSourcePolicyV1::Pooled,
            resource_revision: resource()?,
            unit_revision: unit()?,
            requested: 1,
            fulfilled: 0,
            minimum_useful: 1,
            partial_fulfillment: PartialFulfillmentPolicy::AcceptPartial,
            alternative_group: None,
            due_at: SimTime::EPOCH,
            expires_at,
            priority: 1,
            tie_break: ResourceTieBreakKey::new(format!("bench:tie:{index}"))?,
            admitted_sequence: 0,
            protected_floor_policy: None,
            protection_override_class: None,
            status: DemandStatus::Open,
            rejection_reason: None,
        })?;
    }
    Ok(state)
}

/// `state` with its byte cap at its own size and a little more. An operation
/// must also leave the maintenance reserve of the cap free, so none that
/// grows the root fits.
fn without_room(mut state: ResourceState) -> BenchResult<ResourceState> {
    state.limits.max_state_bytes = serde_json::to_vec(&state)?.len() + 1_024;
    state.limits.validate()?;
    Ok(state)
}

/// A run of `state` at the epoch, with `people` accepted requesters among
/// its entities.
fn run_of(state: ResourceState, people: usize) -> BenchResult<Canwu> {
    let mut entities = vec![
        EntityRef::Person(PersonId::new(CUSTODIAN)),
        EntityRef::Person(PersonId::new(PASS_REQUESTER)),
    ];
    entities.extend(
        (0..people)
            .map(|index| EntityRef::Person(PersonId::new(ACCEPTED_REQUESTER_BASE + index as u64))),
    );
    let scenario =
        Scenario::new(SimTime::EPOCH, entities).with_domain_records(state.into_records()?);
    let resource = ResourcePlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&resource];
    Ok(Canwu::new_with_plugins(SEED, scenario, &plugins)?)
}

/// A run on a root with archive history, as the boundary arm of the G-140
/// owed measurements built it: the horizon host's run of one-month `H`,
/// 600 rejected operations a month, and the suggested step budget, driven
/// until a cut has moved and its prune pass has ended; its root restored
/// with an empty filter, so each pass's key lookup reads the archive
/// window. Returns the run and what it was built from.
fn archive_run() -> BenchResult<(Canwu, Value)> {
    eprintln!("driving the horizon host to its first moving cut");
    let started = Instant::now();
    let mut config = HostConfig::monthly(Mix::All, 600, ResourceArchiveStepBudgetV1::suggested());
    config.min_age_days = host::DAYS_A_MONTH;
    let mut base = Host::new(config)?;
    let reached = base.run_until(12, |host| {
        host.moving_advances()
            .any(|advance| advance.pass_end_day.is_some())
    })?;
    if !reached {
        return Err("the horizon host's cut did not move within 12 months".into());
    }
    let state = with_filter(base.state()?, None, 0)?;
    let at = base.run.time();
    let run = run_from_state(state, at, &base.store)?;
    let described = json!({
        "host": config.describe(),
        "months": base.month(),
        "filter": "empty",
        "drive_ms": milliseconds(started),
    });
    Ok((run, described))
}

// ---------------------------------------------------------------------------
// Samples
// ---------------------------------------------------------------------------

// The G-145 reservation tally mismatches of a run (g145-strip).
const TALLY_MISMATCH: &str = canwu_resource::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC; // g145-strip
const PLUGIN: &str = canwu_resource::PLUGIN_NAME; // g145-strip

struct Sample {
    settle_ms: f64,
    handler_ms: Option<f64>,
    applied: usize,
    rejected: usize,
    unsettled: usize,
    /// The fork's resource settlement fallbacks: zero on a quiet bench.
    fallbacks: u64,
    /// Its reservation tally mismatches (G-145): zero on a quiet bench (g145-strip).
    tally_mismatches: u64, // g145-strip
    /// One copy of the live root the boundary left: the output batch's and
    /// the expiry sweep's copy.
    root_copy_ms: f64,
    start_utc: String,
    end_utc: String,
}

/// The resource plugin's lifecycle handler time in `profile`.
fn lifecycle_ms(profile: &BoundaryProfile) -> f64 {
    profile
        .handlers
        .iter()
        .filter(|handler| {
            handler.plugin == "canwu-resource" && handler.name == "settle-resource-lifecycle-v1"
        })
        .map(|handler| handler.elapsed_micros as f64 / 1_000.0)
        .sum()
}

/// Settles one boundary of `passes` passes of `arm` on a fresh fork of
/// `run`; the rejected arm's passes come from `rejecter`.
fn sample(
    run: &Canwu,
    arm: Arm,
    rejecter: &KnowledgeHolderRef,
    passes: usize,
    tag: &str,
) -> BenchResult<Sample> {
    let mut fork = run.fork();
    fork.set_boundary_profiling(true);
    let at = fork.time() + SimDuration::minutes(1);
    let (_, root) = resource_state(&fork)?.ok_or("the resource root is missing")?;
    let revision = root.state_revision.get();
    drop(root);
    let keys = (0..passes)
        .map(|index| ResourceOperationKey::new(format!("bench:settle:{tag}:{index}")))
        .collect::<Result<Vec<_>, _>>()?;
    for (index, key) in keys.iter().enumerate() {
        let (requester, expected) = match arm {
            Arm::Rejected => (rejecter.clone(), revision),
            Arm::Accepted | Arm::Refused => (accepted_requester(index), revision + index as u64),
        };
        enqueue_resource_allocation(
            &mut fork,
            at,
            &requester,
            &ResourceAllocationRequestV1 {
                operation_key: key.clone(),
                expected_state_revision: ResourceRevision::new(expected)?,
                at,
                candidate_limit: 1,
            },
        )?;
    }
    let start_utc = utc_now();
    let started = Instant::now();
    fork.settle_boundary(BoundaryRequest::at(at))?;
    let settle_ms = milliseconds(started);
    let end_utc = utc_now();
    let handler_ms = fork
        .take_boundary_profiles()
        .profiles
        .pop()
        .map(|profile| lifecycle_ms(&profile));
    let (_, root) = resource_state(&fork)?.ok_or("the resource root is missing")?;
    let copied = Instant::now();
    let copy = std::hint::black_box(ResourceState::clone(&root));
    let root_copy_ms = milliseconds(copied);
    drop(copy);
    let mut sample = Sample {
        settle_ms,
        handler_ms,
        applied: 0,
        rejected: 0,
        unsettled: 0,
        fallbacks: canwu_resource::resource_settle_fallback_count(fork.plugin_host_diagnostics()),
        tally_mismatches: fork.plugin_host_diagnostics().count(PLUGIN, TALLY_MISMATCH), // g145-strip
        root_copy_ms,
        start_utc,
        end_utc,
    };
    for key in &keys {
        match root.outcomes.get(key).map(|outcome| &outcome.status) {
            Some(ResourceOperationStatus::Applied) => sample.applied += 1,
            Some(_) => sample.rejected += 1,
            None => sample.unsettled += 1,
        }
    }
    Ok(sample)
}

/// Every sample of `arm` at each size, warm-up first.
fn measure_arm(arm: Arm, options: &Options, warnings: &mut Vec<String>) -> BenchResult<Value> {
    let largest = options.sizes.iter().copied().max().unwrap_or(0);
    let mut history = Value::Null;
    let mut rejecter = person(PASS_REQUESTER);
    let shared = match (arm, options.demands) {
        (Arm::Rejected, _) if options.history == History::Archive => {
            let (run, described) = archive_run()?;
            history = described;
            rejecter = pass_requester();
            Some(run)
        }
        (Arm::Rejected, _) => Some(run_of(opening_state()?, 0)?),
        (Arm::Accepted, Demands::Fixed(count)) => Some(run_of(
            with_demands(opening_state()?, count)?,
            count.max(largest),
        )?),
        (Arm::Accepted, Demands::PerPass) | (Arm::Refused, _) => None,
    };
    let archive_history = !history.is_null();
    let mut sizes = Vec::new();
    for &size in &options.sizes {
        // The refused arm's size is its root's demands; it settles one pass.
        let passes = if arm == Arm::Refused { 1 } else { size };
        let own;
        let run = match &shared {
            Some(run) => run,
            None => {
                let state = with_demands(opening_state()?, size)?;
                own = if arm == Arm::Refused {
                    run_of(without_room(state)?, size)?
                } else {
                    run_of(state, size)?
                };
                &own
            }
        };
        eprintln!("  {} at size {size}, {passes} passes", arm.label());
        sample(run, arm, &rejecter, passes, &format!("warmup:{passes}"))?;
        let mut list = Vec::with_capacity(options.samples);
        for round in 0..options.samples {
            list.push(sample(
                run,
                arm,
                &rejecter,
                passes,
                &format!("{passes}:{round}"),
            )?);
        }
        // Every pass settles as its arm says, or the figure measures
        // something else (a skip is fast and meaningless).
        let (expected_applied, expected_rejected, expected_unsettled) = match arm {
            Arm::Rejected => (0, passes, 0),
            Arm::Accepted => (passes, 0, 0),
            Arm::Refused => (0, 0, passes),
        };
        if list.iter().any(|sample| {
            sample.applied != expected_applied
                || sample.rejected != expected_rejected
                || sample.unsettled != expected_unsettled
        }) {
            warnings.push(format!(
                "{} at size {size}: (applied, rejected, unsettled) {:?}, expected \
                 ({expected_applied}, {expected_rejected}, {expected_unsettled}) each",
                arm.label(),
                list.iter()
                    .map(|sample| (sample.applied, sample.rejected, sample.unsettled))
                    .collect::<Vec<_>>()
            ));
        }
        let settle: Vec<f64> = list.iter().map(|sample| sample.settle_ms).collect();
        let handler: Vec<f64> = list.iter().filter_map(|sample| sample.handler_ms).collect();
        let copy: Vec<f64> = list.iter().map(|sample| sample.root_copy_ms).collect();
        // Any fallbacks are a STOP (G-144, `<CMD-4>`): the bin warns, and fails after its report.
        let fallbacks: Vec<u64> = list.iter().map(|sample| sample.fallbacks).collect();
        let fallbacks_seen = fallbacks.iter().any(|&count| count > 0);
        warnings.extend(fallbacks_seen.then(|| format!("{passes}: fallbacks {fallbacks:?}")));
        // So are tally mismatches (G-145) (g145-strip).
        let tally: Vec<u64> = list.iter().map(|sample| sample.tally_mismatches).collect(); // g145-strip
        let tally_seen = tally.iter().any(|&count| count > 0); // g145-strip
        warnings.extend(tally_seen.then(|| format!("{passes}: tally mismatches {tally:?}"))); // g145-strip
        sizes.push(json!({
            "passes": passes,
            "size": size,
            "settle_boundary": spread(&settle),
            "fallbacks": list.iter().map(|sample| sample.fallbacks).sum::<u64>(),
            "tally_mismatches": tally.iter().sum::<u64>(), // g145-strip
            "lifecycle_handler": spread(&handler),
            "root_copy": spread(&copy),
            "per_sample": list
                .iter()
                .map(|sample| json!({
                    "settle_ms": sample.settle_ms,
                    "lifecycle_handler_ms": sample.handler_ms,
                    "applied": sample.applied,
                    "rejected": sample.rejected,
                    "unsettled": sample.unsettled,
                    "fallbacks": sample.fallbacks,
                    "tally_mismatches": sample.tally_mismatches, // g145-strip
                    "root_copy_ms": sample.root_copy_ms,
                    "start_utc": sample.start_utc,
                    "end_utc": sample.end_utc,
                }))
                .collect::<Vec<_>>(),
        }));
    }
    Ok(json!({
        "arm": arm.label(),
        "demands": match arm {
            Arm::Rejected => "none".to_owned(),
            Arm::Accepted => options.demands.label(),
            Arm::Refused => "per-size".to_owned(),
        },
        "archive_history": archive_history,
        "history": history,
        "sizes": sizes,
    }))
}

fn main() -> BenchResult<()> {
    let options = options()?;
    let started_utc = utc_now();
    let started = Instant::now();
    let mut warnings = Vec::new();
    let mut arms = Vec::new();
    for &arm in &options.arms {
        arms.push(measure_arm(arm, &options, &mut warnings)?);
    }
    let report = json!({
        "bench": "resource-settle-bench",
        "gap": "G-142",
        "canwu_resource_semantic_hash": canwu_resource::RESOURCE_SEMANTIC_HASH,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "started_utc": started_utc,
        "ended_utc": utc_now(),
        "elapsed_ms": milliseconds(started),
        "sizes": options.sizes,
        "samples": options.samples,
        "demands": options.demands.label(),
        "history": options.history.label(),
        "arms": arms,
        "warnings": warnings,
    });
    let text = serde_json::to_string_pretty(&report)?;
    match &options.output {
        Some(path) => fs::write(path, text)?,
        None => println!("{text}"),
    }
    let fallbacks = warnings.iter().any(|warning| warning.contains("fallbacks"));
    assert!(!fallbacks, "fallbacks: a quiet bench has none");
    let tally = warnings.iter().any(|w| w.contains("tally mismatches")); // g145-strip
    assert!(!tally, "tally mismatches: a quiet bench has none"); // g145-strip
    Ok(())
}
