//! Resource filter profile (G-140, design revision 8, §11 test 25): what the
//! duplicate checks behind the archive horizon add to a boundary, cold and
//! warm, and what the filter cache's prefill costs.
//!
//! **What it measures.** A real opted-in run (the shared host driver,
//! `resource_horizon_host.rs`) advances its horizon until a cut has moved
//! and its prune pass has ended. Its filter in force is then extended to
//! 10^5, 10^6 and 3·10^6 keys (smoke: 2·10^4) with the crate's own
//! `extend_resource_archive_filter`, each key the `Outcome` entry of a
//! rejected operation, encoded as a horizon build encodes it; the root is
//! restored with that filter (a fresh run, so a fresh attachment and a cold
//! cache). Each measured boundary is settled on a fork of the restored run
//! (forks share the attachment, so the cache warms across them) and
//! settles 2,048 rejected allocation passes under fresh operation keys:
//! each misses the window index and walks the filter to `Absent`. The
//! figure is the boundary's time minus the same boundary on a restore of
//! the same root with an empty filter (same cut, no filter page to read):
//! the time the filter adds. It prints, side by side:
//!
//! - **no cache** (cap 0): boundaries 1-5;
//! - **cold, no prefill:** boundaries 1, 2, 5, 10, 15, 20, 40 and 100 after
//!   the restore;
//! - **the prefill** at load (`prefill_resource_archive_filter_cache`): its
//!   time, pages read, bytes cached and `complete`, on the in-memory store
//!   and (`--file-store`) on a file store that reads each page from disk;
//! - the same boundary sequence **after the prefill**;
//! - **warm** (the median of boundaries 2-10 after the prefill);
//! - **the boundary right after a monthly close**, without and with the
//!   incremental prefill: the warm run is driven through one more month by
//!   the host driver until its advance closes, then measured on forks.
//!
//! It also prints the cache bytes, the filter pages each boundary read from
//! the store, and the restore check's time.
//!
//! **CM Design's lines (rulings 1 and, of 2026-12-11, 3; §6):** a warm
//! figure over **10 ms** at up to 3·10^6 keys with the default cache cap, or
//! a prefill over **1 s at 10^6 keys**, goes to CM Design before the build
//! continues. Each case prints `to_cm_design` with the line it crossed.
//!
//! Run it in release mode: `cargo run --release --bin
//! resource-filter-profile -- --preset full [--file-store]`.

#[path = "../resource_horizon_host.rs"]
#[allow(dead_code)]
mod host;

use canwu_api::{ArchiveSweepFloorV1, BoundaryRequest, Canwu, SimDuration};
use canwu_resource::{
    ResourceAllocationRequestV1, ResourceArchiveStepBudgetV1, ResourceCancelDemandRequestV1,
    ResourceDemandId, ResourceLimitsV1, ResourceOperationKey, ResourceOperationRequestV1,
    ResourceRevision, ResourceState, check_resource_archive_restore, enqueue_resource_allocation,
    prefill_resource_archive_filter_cache, resource_state,
};
use host::{
    Host, HostConfig, HostResult, MemoryStore, Mix, inflate_filter, milliseconds, pass_requester,
    run_from_state, run_from_state_with, with_filter,
};
use serde_json::{Value, json};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

/// Fresh operation keys a measured boundary settles (§11 test 25).
const ITEMS: usize = 2_048;
/// CM Design's warm line, in ms added to a 2,048-item boundary.
const WARM_LINE_MS: f64 = 10.0;
/// CM Design's prefill line at 10^6 keys, in ms.
const PREFILL_LINE_MS: f64 = 1_000.0;

/// One measured boundary.
#[derive(Clone, Copy, Debug)]
struct Sample {
    index: usize,
    ms: f64,
    settled: usize,
    filter_loads: u64,
}

/// Settles one boundary of `ITEMS` fresh rejected allocation passes on a
/// fork of `run`, timing `settle_boundary` only.
fn boundary(run: &Canwu, store: &MemoryStore, label: &str, index: usize) -> HostResult<Sample> {
    let mut fork = run.fork();
    let at = fork.time() + SimDuration::minutes(1);
    let (_, root) = resource_state(&fork)?.ok_or("the resource root is missing")?;
    let before = root.outcomes.len();
    for item in 0..ITEMS {
        enqueue_resource_allocation(
            &mut fork,
            at,
            &pass_requester(),
            &ResourceAllocationRequestV1 {
                operation_key: ResourceOperationKey::new(format!(
                    "profile:fresh:{label}:{index}:{item}"
                ))?,
                expected_state_revision: root.state_revision,
                at,
                candidate_limit: 1,
            },
        )?;
    }
    drop(root);
    let traffic = store.traffic();
    let started = Instant::now();
    fork.settle_boundary(BoundaryRequest::at(at))?;
    let ms = milliseconds(started);
    let filter_loads = store.traffic().since(traffic).filter_loads;
    let (_, root) = resource_state(&fork)?.ok_or("the resource root is missing")?;
    Ok(Sample {
        index,
        ms,
        settled: root.outcomes.len().saturating_sub(before),
        filter_loads,
    })
}

/// Boundaries 1..=`last` on forks of `run`, keeping those in `keep`.
fn sequence(
    run: &Canwu,
    store: &MemoryStore,
    label: &str,
    last: usize,
    keep: &[usize],
) -> HostResult<Vec<Sample>> {
    let mut kept = Vec::new();
    for index in 1..=last {
        let sample = boundary(run, store, label, index)?;
        if keep.contains(&index) {
            kept.push(sample);
        }
    }
    Ok(kept)
}

fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some(values[values.len() / 2])
}

/// The samples beside the baseline at the same index: the time the filter
/// adds.
fn report_sequence(samples: &[Sample], baseline: &[Sample]) -> Value {
    Value::Array(
        samples
            .iter()
            .map(|sample| {
                let base = baseline
                    .iter()
                    .find(|base| base.index == sample.index)
                    .or_else(|| baseline.last());
                json!({
                    "boundary": sample.index,
                    "boundary_ms": sample.ms,
                    "baseline_ms": base.map(|base| base.ms),
                    "added_ms": base.map(|base| sample.ms - base.ms),
                    "filter_pages_read_from_store": sample.filter_loads,
                    "settled_operations": sample.settled,
                })
            })
            .collect(),
    )
}

fn cache_bytes(run: &Canwu) -> Option<u64> {
    run.archive_object_cache()
        .map(|handle| handle.cache().cached_bytes())
}

/// A provider that reads every object from its own file, as a disk store
/// would: `<dir>/<namespace>/<id>`.
struct FileStore {
    dir: PathBuf,
}

impl FileStore {
    fn mirror(store: &MemoryStore, dir: &Path) -> HostResult<Self> {
        store.for_each_object(|namespace, id, bytes| {
            let folder = dir.join(namespace);
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(id), bytes)?;
            Ok(())
        })?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }
}

impl canwu_api::PluginArchiveObjectProvider for FileStore {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_api::CanwuError> {
        match fs::read(self.dir.join(namespace).join(object_id)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(canwu_api::CanwuError::new(
                canwu_api::ErrorCode::InvalidArchive,
                error.to_string(),
            )),
        }
    }
}

/// The request digest of a rejected operation, for the filter's entries.
fn template_request_digest() -> HostResult<String> {
    let mut state = ResourceState::empty(ResourceLimitsV1::canonical())?;
    let outcome = state.apply_operation(&ResourceOperationRequestV1::CancelDemand(
        ResourceCancelDemandRequestV1 {
            operation_key: ResourceOperationKey::new("profile:template:0")?,
            demand: ResourceDemandId::new("profile:missing:0")?,
            expected_demand_revision: ResourceRevision::INITIAL,
        },
    ))?;
    Ok(outcome.request_digest)
}

struct Options {
    preset: String,
    machine: String,
    recorded_on: String,
    output: Option<PathBuf>,
    file_store: bool,
}

fn options() -> Result<Options, Box<dyn std::error::Error>> {
    let mut options = Options {
        preset: "smoke".to_owned(),
        machine: "local-machine".to_owned(),
        recorded_on: "unspecified".to_owned(),
        output: None,
        file_store: false,
    };
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| arguments.next().ok_or(format!("{name} requires a value"));
        match argument.as_str() {
            "--preset" => options.preset = value("--preset")?,
            "--machine" => options.machine = value("--machine")?,
            "--recorded-on" => options.recorded_on = value("--recorded-on")?,
            "--output" => options.output = Some(PathBuf::from(value("--output")?)),
            "--file-store" => options.file_store = true,
            "--help" | "-h" => {
                println!(
                    "Canwu resource filter profile (G-140 test 25)\n\n\
                     --preset smoke|full\n\
                     --file-store       also prefill from a store that reads files\n\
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

/// One filter size: every sequence, the prefill and the monthly close.
#[allow(clippy::too_many_lines)]
fn size_case(
    base: &Host,
    state: &ResourceState,
    filter: &host::InflatedFilter,
    keep: &[usize],
    file_store: bool,
) -> HostResult<Value> {
    let store = &base.store;
    let at = base.run.time();
    let last = keep.iter().copied().max().unwrap_or(1);
    let filtered = with_filter(state.clone(), filter.root.clone(), filter.count)?;
    let bare = with_filter(state.clone(), None, 0)?;
    eprintln!("  baseline (empty filter)");
    let baseline_run = run_from_state(bare, at, store)?;
    let baseline = sequence(&baseline_run, store, "baseline", last, keep)?;
    drop(baseline_run);

    eprintln!("  no cache");
    let mut uncached = run_from_state(filtered.clone(), at, store)?;
    uncached.set_archive_object_cache_bytes(0);
    let no_cache = sequence(&uncached, store, "uncached", 5, &[1, 2, 3, 4, 5])?;
    drop(uncached);

    eprintln!("  cold, no prefill");
    let cold_run = run_from_state(filtered.clone(), at, store)?;
    let cold = sequence(&cold_run, store, "cold", last, keep)?;
    let cold_cache_bytes = cache_bytes(&cold_run);
    drop(cold_run);

    eprintln!("  prefill");
    let warm_run = run_from_state(filtered.clone(), at, store)?;
    let started = Instant::now();
    check_resource_archive_restore(&warm_run, store, &ArchiveSweepFloorV1::default())?;
    let restore_check_ms = milliseconds(started);
    let handle = warm_run
        .archive_object_cache()
        .ok_or("the restored run has no store attached")?;
    let root = filter.root.clone().ok_or("the filter is empty")?;
    let prefill = prefill_resource_archive_filter_cache(&handle, &root)?;
    let prefill_ms = prefill.elapsed.as_secs_f64() * 1_000.0;
    let prefilled = sequence(&warm_run, store, "prefilled", last, keep)?;
    let mut warm_ms: Vec<f64> =
        sequence(&warm_run, store, "warm", 10, &[2, 3, 4, 5, 6, 7, 8, 9, 10])?
            .iter()
            .map(|sample| sample.ms)
            .collect();
    let mut baseline_ms: Vec<f64> = baseline.iter().map(|sample| sample.ms).collect();
    let baseline_median = median(&mut baseline_ms);
    let warm_median = median(&mut warm_ms);
    let warm = match (warm_median, baseline_median) {
        (Some(warm), Some(base)) => Some(warm - base),
        _ => None,
    };

    let file_prefill = if file_store {
        eprintln!("  file store prefill");
        let dir = env::temp_dir().join(format!(
            "canwu-resource-filter-profile-{}-{}",
            std::process::id(),
            filter.count
        ));
        let mirrored = FileStore::mirror(store, &dir)?;
        let file_run = run_from_state_with(filtered.clone(), at, Arc::new(mirrored))?;
        let handle = file_run
            .archive_object_cache()
            .ok_or("the file-store run has no store attached")?;
        let report = prefill_resource_archive_filter_cache(&handle, &root)?;
        drop(file_run);
        let _ = fs::remove_dir_all(&dir);
        Some(json!({
            "ms": report.elapsed.as_secs_f64() * 1_000.0,
            "pages_read": report.pages_read,
            "bytes_cached": report.bytes_cached,
            "complete": report.complete,
        }))
    } else {
        None
    };

    eprintln!("  monthly close");
    let mut closer = base.with_run(warm_run.fork());
    let closed = closer.run_until_close(2 * host::DAYS_A_MONTH)?;
    let close = if closed {
        let after_close = closer.run.fork();
        let without = boundary(&after_close, store, "after-close", 1)?;
        let handle = after_close
            .archive_object_cache()
            .ok_or("the run has no store attached")?;
        let new_root = host_filter_root(&after_close)?;
        let incremental = match &new_root {
            Some(root) => Some(prefill_resource_archive_filter_cache(&handle, root)?),
            None => None,
        };
        let with = boundary(&after_close, store, "after-close-prefilled", 1)?;
        let base_ms = baseline_median.unwrap_or_default();
        Some(json!({
            "added_keys": closer.advances.last().map(|advance| advance.filter_keys),
            "without_incremental_prefill_added_ms": without.ms - base_ms,
            "incremental_prefill_ms": incremental
                .as_ref()
                .map(|report| report.elapsed.as_secs_f64() * 1_000.0),
            "incremental_prefill_pages_read": incremental.as_ref().map(|report| report.pages_read),
            "with_incremental_prefill_added_ms": with.ms - base_ms,
            "note": "the incremental prefill follows the boundary measured without it, \
                     which already read part of the rewritten top levels",
        }))
    } else {
        None
    };

    let mut lines = Vec::new();
    if let Some(warm) = warm
        && warm > WARM_LINE_MS
    {
        lines.push(format!(
            "warm {warm:.2} ms added is over the {WARM_LINE_MS} ms line"
        ));
    }
    if (900_000..=1_100_000).contains(&filter.count) && prefill_ms > PREFILL_LINE_MS {
        lines.push(format!(
            "prefill {prefill_ms:.0} ms at 10^6 keys is over the {PREFILL_LINE_MS} ms line"
        ));
    }
    Ok(json!({
        "filter_keys": filter.count,
        "items_per_boundary": ITEMS,
        "restore_check_ms": restore_check_ms,
        "baseline_empty_filter": report_sequence(&baseline, &baseline),
        "no_cache": report_sequence(&no_cache, &baseline),
        "cold_without_prefill": report_sequence(&cold, &baseline),
        "cold_cache_bytes_after_sequence": cold_cache_bytes,
        "prefill": {
            "ms": prefill_ms,
            "pages_read": prefill.pages_read,
            "bytes_cached": prefill.bytes_cached,
            "complete": prefill.complete,
            "cm_design_line_ms_at_1e6": PREFILL_LINE_MS,
        },
        "prefill_file_store": file_prefill,
        "after_prefill": report_sequence(&prefilled, &baseline),
        "warm_added_ms": warm,
        "warm_cm_design_line_ms": WARM_LINE_MS,
        "after_monthly_close": close,
        "to_cm_design": lines,
    }))
}

fn host_filter_root(run: &Canwu) -> HostResult<Option<String>> {
    Ok(canwu_resource::resource_archive_filter_root(run)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = options()?;
    let (sizes, keep): (&[u64], &[usize]) = match options.preset.as_str() {
        "smoke" => (&[20_000], &[1, 2, 5, 10]),
        "full" => (
            &[100_000, 1_000_000, 3_000_000],
            &[1, 2, 5, 10, 15, 20, 40, 100],
        ),
        other => return Err(format!("unsupported preset: {other}").into()),
    };

    // A real run whose cut has moved and whose prune pass has ended: H of
    // one month, 600 rejected operations a month, the suggested budget.
    eprintln!("driving the base run to its first moving cut");
    let mut config = HostConfig::monthly(Mix::All, 600, ResourceArchiveStepBudgetV1::suggested());
    config.min_age_days = host::DAYS_A_MONTH;
    let mut base = Host::new(config)?;
    let reached = base.run_until(12, |host| {
        host.moving_advances()
            .any(|advance| advance.pass_end_day.is_some())
    })?;
    if !reached {
        return Err("the base run's cut did not move within 12 months".into());
    }
    let state = base.state()?;
    let horizon = state
        .archive_horizon
        .clone()
        .ok_or("the base run has no horizon state")?;
    let request_digest = template_request_digest()?;

    let mut cases = Vec::with_capacity(sizes.len());
    let mut root = horizon.filter_root.clone();
    let mut count = horizon.filter_count;
    for &size in sizes {
        eprintln!("filter of {size} keys");
        let filter = inflate_filter(&base.store, root.clone(), count, size, &request_digest)?;
        root = filter.root.clone();
        count = filter.count;
        let mut case = size_case(&base, &state, &filter, keep, options.file_store)?;
        case["filter_build_ms"] = json!(filter.build_ms);
        case["filter_pages_written"] = json!(filter.pages_written);
        cases.push(case);
    }

    let report = json!({
        "benchmark": "resource-filter-profile",
        "preset": options.preset,
        "machine": options.machine,
        "recorded_on": options.recorded_on,
        "source": {
            "git_commit": command_output("git", &["rev-parse", "HEAD"]),
            "git_dirty": !command_output("git", &["status", "--porcelain"]).is_empty(),
            "rustc": command_output("rustc", &["-vV"]),
        },
        "base_run": {
            "config": base.config.describe(),
            "cut_revision": horizon.cut_revision(),
            "real_filter_keys": horizon.filter_count,
        },
        "cm_design_lines": {
            "warm_added_ms": WARM_LINE_MS,
            "prefill_ms_at_1e6_keys": PREFILL_LINE_MS,
        },
        "cases": cases,
    });
    let text = serde_json::to_string_pretty(&report)?;
    match options.output {
        Some(path) => fs::write(path, text)?,
        None => println!("{text}"),
    }
    Ok(())
}
