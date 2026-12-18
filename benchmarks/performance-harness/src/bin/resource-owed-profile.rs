//! G-140's owed measurements (CM Design, before CM moves its pin to 0.32.0):
//! the horizon filter walk timed alone, and whose cost the 7–10 s base of
//! test 25's empty-filter boundary is.
//!
//! Both start from the base run of test 25 (`resource-filter-profile`): the
//! shared host driver (`resource_horizon_host.rs`) drives a run opted into
//! the horizon (H of one month, 600 rejected allocation passes a month, the
//! suggested step budget) until a cut has moved and its prune pass has
//! ended. Measurement 2 runs first, on the store as the drive left it;
//! measurement 1 then inflates the filter in that store.
//!
//! **Measurement 1: the filter walk alone** (`walk`), for filters of 10^5,
//! 10^6 and 3·10^6 keys (smoke: 2·10^4) built as test 25 builds them
//! (`inflate_filter`, `with_filter`). No boundary, enqueue or settle runs
//! around a lookup.
//!
//! - **Host path, in-memory store** (`host_store_pass_1`, `_pass_2`): each
//!   lookup is `archived_resource_terminal_record`, the host form of the
//!   lookup a boundary's duplicate check makes (`lookup_terminal_record`):
//!   the window (head directory and lookup index), then, behind the cut,
//!   the filter walk (`find_filter_entry`) through `StoreFilterPages`, which
//!   reads, authenticates and decodes every page on the path from the store
//!   and caches nothing. So this is the **cold** walk, on every pass: there
//!   is no cache on this path to warm, and pass 2 (the same keys again)
//!   differs from pass 1 only by the CPU's caches. Each key is looked up on
//!   the root with the filter and on a control root with no filter root
//!   (same cut and window, so the lookup stops after the window), in
//!   alternating order; the **walk alone** is the paired difference, per
//!   lookup. The store's `filter_loads` give the pages each walk read.
//!   2,048 keys never archived (`absent`, the duplicate check of a fresh
//!   operation) and 2,048 keys in the filter (`present`, answered
//!   `BehindHorizon(Filtered)`).
//! - **Direct arms** (`direct`, CM Design's ruling: measure directly): the walk
//!   a boundary's duplicate check makes, through
//!   `diagnostic_resource_archive_filter_lookup` (canwu-resource,
//!   `#[doc(hidden)]`). It runs the boundary's own page source (`ScopedFilterPages`):
//!   the root read once per scope through the run's provider and kept in the
//!   scope slot, every page below it from the run's archive object cache,
//!   read through the provider and inserted on a miss. One scope slot stands
//!   for one boundary, so each pass of 2,048 lookups shares one. The cache
//!   has its default cap, as a boundary's. Arms, each on a fresh restore:
//!   **cold** (nothing cached; absent and present keys each on their own
//!   restore), **warm after the prefill** (`prefill_resource_archive_filter_cache`
//!   first) and **warm after one full pass** (the same absent and present
//!   keys walked once first, in another scope). Each reports p50, p99, max
//!   and total, and the filter pages and objects read through the provider.
//! - **Derived** (`derived_from_prefill`, kept beside the direct figure for
//!   comparison): on a fresh restore with the cache cap raised to hold the
//!   whole filter, the prefill reads every page cold, then runs again with
//!   every page a cache hit; the revisit's time per page, times the pages
//!   host pass 1 walked, estimates the warm walk.
//! - **File store** (`--file-store`): the host path again, from a store that
//!   reads each object from its own file (the window's objects and the live
//!   filter pages, written just before, so mostly from the OS cache).
//!
//! CM's line: a **direct** warm total for 2,048 lookups over **10 ms** at up
//! to 10^6 keys prints a `to_cm_design` STOP line; at 3·10^6 the line is
//! printed without a STOP. The derived figure's lines are kept apart
//! (`derived_lines`) and do not go to CM Design.
//!
//! `--part walk-direct` runs the direct arms with host pass 1 and the
//! derived figure only (no host pass 2, no file store).
//!
//! **Measurement 2: the boundary's base** (`boundary`). Four arms, each a
//! restore with the same records:
//!
//! - **horizon on, rejected:** the base run's root with an empty filter
//!   (same cut), as test 25's baseline; passes of a requester that owns no
//!   demand, so every pass is one recorded rejection (the first for
//!   authority, the rest for a stale state revision, as in test 25);
//! - **horizon off, rejected:** a second run activated without
//!   `ResourceLimitsV1::archive_horizon`, driven by the same driver through
//!   the same days with the same workload (`advances` off, so ordinary
//!   commits only): the same archived records, all in its window, no cut
//!   and no filter; the same passes;
//! - **horizon on / off, accepted:** each root with a stock account and one
//!   open demand of 1 for each of N requesters; pass `i` is requester `i`'s
//!   and names the state revision it settles at, so each is applied.
//!
//! Every run holds the same persons (the requesters included) in every arm.
//! Each sample settles N passes (256, 512, 1,024 and 2,048; smoke: 64 and
//! 128) in one boundary on a fresh fork of its arm's restore, with the
//! kernel's boundary profile on; `enqueue` and `settle_boundary` are timed
//! apart. Arms alternate, their order rotating each round, after one
//! unrecorded warm-up sample each; at least 7 samples an arm and size (full:
//! 9). It prints each arm's median and spread, a fit of the median over N
//! (fixed part and per-pass part), the kernel profile's split (each plugin
//! handler and each engine phase, median over samples), and the horizon's
//! cost: horizon on minus horizon off, median.
//!
//! `--samples N` and `--sizes 256,512[,…]` override the preset's samples
//! and pass sizes (the quiet rerun: 25 samples at 256 and 512).
//!
//! CM's line: horizon on with an empty filter more than **10 ms** per
//! boundary over horizon off prints a `to_cm_design` STOP line, a 0.32.1
//! item; otherwise a one-line name for where the base goes.
//!
//! **Measurement 2, the per-pass duplicate check** (`duplicate-check`): the
//! archive part of the duplicate check a boundary runs for each pass,
//! `diagnostic_resource_duplicate_check` (canwu-resource, hidden): the same
//! function (`archived_outcome_with`) the boundary's check calls, window
//! read and then, behind a cut, the filter walk, through the run's provider,
//! object cache and one scope slot a round. 2,048 fresh keys a round (smoke:
//! 256), timed per key, on a restore with the horizon on and an empty filter
//! and on the horizon-off restore, arms alternating each round; at least 25
//! rounds (`--samples` overrides). It isolates G-140's per-pass cost from the
//! lifecycle settle that grows as the square of the passes. CM's line: the
//! paired median difference, per 2,048 keys, over **10 ms** prints a STOP.
//!
//! **Scope memory (W1 fix 1):** each direct pass and duplicate-check round
//! prints the bytes its scope held at its end (its peak: a scope only
//! grows; `scope_held_bytes_peak`) and the time to drop the scope after the
//! pass (`scope_teardown_ms`, which a boundary pays at its end); each
//! boundary sample prints its archive scope's peak (`scope_peak_bytes`,
//! from this thread's scope account). The scope's cap is 32 MiB.
//!
//! **Load record:** every sample and round records its UTC start and end
//! (millisecond precision) and, on Linux, `/proc/loadavg` at both ends, so
//! that a load sampler run beside it can be joined by time.
//!
//! Run it in release mode: `cargo run --release --bin resource-owed-profile
//! -- --preset smoke|full [--part all|walk|walk-direct|boundary|duplicate-check]
//! [--samples N] [--sizes 256,512] [--filter-sizes 100000,1000000] [--file-store]
//! [--output PATH]`.
//!
//! `--filter-sizes` (ascending filter key counts) overrides the preset's
//! filter sizes for every walk arm, `walk-direct` included; each filter is
//! grown from the one before.

#[path = "../resource_horizon_host.rs"]
#[allow(dead_code)]
mod host;

use canwu_api::{
    ArchiveObjectCacheHandle, ArchivedRecordV1, BoundaryProfile, BoundaryRequest, Canwu,
    SimDuration, SimTime,
};
use canwu_resource::{
    RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, ResourceAllocationRequestV1,
    ResourceArchiveDiagnosticScope, ResourceArchiveRetentionHandleV1,
    ResourceArchiveRetentionPhaseV1, ResourceArchiveStepBudgetV1, ResourceArchiveStore,
    ResourceCancelDemandRequestV1, ResourceDemandId, ResourceError, ResourceLimitsV1,
    ResourceOperationKey, ResourceOperationRequestV1, ResourceOperationStatus, ResourceRevision,
    ResourceState, ResourceTerminalRecordKeyV1, archived_resource_terminal_record,
    diagnostic_reset_resource_archive_scope_peak, diagnostic_resource_archive_filter_lookup,
    diagnostic_resource_archive_scope_bytes, diagnostic_resource_duplicate_check,
    enqueue_resource_allocation, live_resource_archive_filter_pages,
    prefill_resource_archive_filter_cache, resource_state,
};
use host::{
    Host, HostConfig, HostResult, InflatedFilter, MemoryStore, Mix, accepted_requester,
    inflate_filter, milliseconds, pass_requester, run_from_state, run_from_state_with_people,
    with_accepted_demands, with_filter,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// CM Design's line for the warm walk: ms for 2,048 lookups.
const WALK_LINE_MS: f64 = 10.0;
/// CM Design's line for G-140's cost: ms added to one boundary.
const BOUNDARY_LINE_MS: f64 = 10.0;
/// The cache cap of the derived warm figure's run: the whole filter fits.
const WARM_CACHE_BYTES: u64 = 1 << 30;

struct Preset {
    filter_sizes: &'static [u64],
    lookups: usize,
    passes: &'static [usize],
    samples: usize,
    prefill_revisits: usize,
    /// Rounds of the per-pass duplicate check.
    duplicate_rounds: usize,
}

const SMOKE: Preset = Preset {
    filter_sizes: &[20_000],
    lookups: 256,
    passes: &[64, 128],
    samples: 3,
    prefill_revisits: 3,
    duplicate_rounds: 3,
};

const FULL: Preset = Preset {
    filter_sizes: &[100_000, 1_000_000, 3_000_000],
    lookups: 2_048,
    passes: &[256, 512, 1_024, 2_048],
    samples: 9,
    prefill_revisits: 5,
    duplicate_rounds: 25,
};

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

fn sorted(values: &[f64]) -> Vec<f64> {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    values
}

/// The nearest-rank percentile of sorted values.
fn percentile(sorted: &[f64], fraction: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((fraction * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    Some(sorted[rank - 1])
}

fn median(values: &[f64]) -> Option<f64> {
    let values = sorted(values);
    if values.is_empty() {
        return None;
    }
    Some(values[values.len() / 2])
}

/// p50, p99, max, mean and total of per-lookup times, in ms.
fn lookup_stats(values: &[f64]) -> Value {
    let ordered = sorted(values);
    let total: f64 = values.iter().sum();
    json!({
        "p50_ms": percentile(&ordered, 0.5),
        "p99_ms": percentile(&ordered, 0.99),
        "max_ms": ordered.last(),
        "mean_ms": if values.is_empty() { None } else { Some(total / values.len() as f64) },
        "total_ms": total,
    })
}

/// Median and spread of samples, in ms.
fn spread(values: &[f64]) -> Value {
    let ordered = sorted(values);
    json!({
        "samples": values.len(),
        "median_ms": median(values),
        "min_ms": ordered.first(),
        "p25_ms": percentile(&ordered, 0.25),
        "p75_ms": percentile(&ordered, 0.75),
        "max_ms": ordered.last(),
        "all_ms": values,
    })
}

/// The least-squares line through `(x, y)`: `(intercept, slope)`.
fn fit(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let mean_x = points.iter().map(|(x, _)| x).sum::<f64>() / n;
    let mean_y = points.iter().map(|(_, y)| y).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|(x, _)| (x - mean_x).powi(2)).sum();
    if sxx == 0.0 {
        return None;
    }
    let sxy: f64 = points
        .iter()
        .map(|(x, y)| (x - mean_x) * (y - mean_y))
        .sum();
    let slope = sxy / sxx;
    Some((mean_y - slope * mean_x, slope))
}

// ---------------------------------------------------------------------------
// Measurement 1: the filter walk alone
// ---------------------------------------------------------------------------

/// A store whose object and filter-page loads can be counted.
trait CountedStore: ResourceArchiveStore {
    /// `(objects loaded, filter pages loaded)` since the store was made.
    fn counts(&self) -> (u64, u64);
}

impl CountedStore for MemoryStore {
    fn counts(&self) -> (u64, u64) {
        let traffic = self.traffic();
        (traffic.loads, traffic.filter_loads)
    }
}

/// A read-only store that reads every object from its own file,
/// `<dir>/<namespace>/<id>`, as a disk store would.
struct FileStore {
    dir: PathBuf,
    loads: AtomicU64,
    filter_loads: AtomicU64,
}

impl FileStore {
    /// Writes every object of `store` outside the filter namespace, and the
    /// filter pages in `filter_pages`, to files under `dir`.
    fn mirror(
        store: &MemoryStore,
        dir: &Path,
        filter_pages: &BTreeSet<String>,
    ) -> HostResult<Self> {
        store.for_each_object(|namespace, id, bytes| {
            if namespace == RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE && !filter_pages.contains(id) {
                return Ok(());
            }
            let folder = dir.join(namespace);
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(id), bytes)?;
            Ok(())
        })?;
        Ok(Self {
            dir: dir.to_path_buf(),
            loads: AtomicU64::new(0),
            filter_loads: AtomicU64::new(0),
        })
    }
}

impl CountedStore for FileStore {
    fn counts(&self) -> (u64, u64) {
        (
            self.loads.load(Ordering::Relaxed),
            self.filter_loads.load(Ordering::Relaxed),
        )
    }
}

impl ResourceArchiveStore for FileStore {
    fn store_resource_archive_object(
        &self,
        _namespace: &str,
        _object_id: &str,
        _bytes: &[u8],
    ) -> Result<(), ResourceError> {
        Err(ResourceError::InvalidLifecycle(
            "the profile's file store is read-only".to_owned(),
        ))
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        self.loads.fetch_add(1, Ordering::Relaxed);
        if namespace == RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE {
            self.filter_loads.fetch_add(1, Ordering::Relaxed);
        }
        match fs::read(self.dir.join(namespace).join(object_id)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(ResourceError::InvalidDefinition(error.to_string())),
        }
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        Err(ResourceError::InvalidLifecycle(
            "the profile's file store is read-only".to_owned(),
        ))
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        Err(ResourceError::InvalidLifecycle(
            "the profile's file store is read-only".to_owned(),
        ))
    }
}

fn answer_label<T, B>(answer: &ArchivedRecordV1<T, B>) -> &'static str {
    match answer {
        ArchivedRecordV1::Found(_) => "found",
        ArchivedRecordV1::BehindHorizon(_) => "behind_horizon",
        ArchivedRecordV1::Absent => "absent",
    }
}

/// One timed host lookup.
struct Timed {
    ms: f64,
    loads: u64,
    filter_loads: u64,
    answer: &'static str,
}

fn timed_lookup<S: CountedStore>(
    state: &ResourceState,
    store: &S,
    key: &ResourceTerminalRecordKeyV1,
) -> HostResult<Timed> {
    let (loads, filter_loads) = store.counts();
    let started = Instant::now();
    let answer = archived_resource_terminal_record(state, store, key)?;
    let ms = milliseconds(started);
    let (after_loads, after_filter_loads) = store.counts();
    Ok(Timed {
        ms,
        loads: after_loads - loads,
        filter_loads: after_filter_loads - filter_loads,
        answer: answer_label(&answer),
    })
}

/// One pass of host-path lookups of `keys`, each on the root with the
/// filter and on the control root without one, in alternating order.
#[derive(Default)]
struct LookupPass {
    with_filter: Vec<f64>,
    control: Vec<f64>,
    walk: Vec<f64>,
    filter_pages: u64,
    window_objects: u64,
    control_filter_pages: u64,
    answers: BTreeMap<&'static str, u64>,
}

impl LookupPass {
    fn run<S: CountedStore>(
        filtered: &ResourceState,
        control: &ResourceState,
        store: &S,
        keys: &[ResourceTerminalRecordKeyV1],
    ) -> HostResult<Self> {
        let mut pass = Self::default();
        for (index, key) in keys.iter().enumerate() {
            let (with, without) = if index % 2 == 0 {
                let without = timed_lookup(control, store, key)?;
                (timed_lookup(filtered, store, key)?, without)
            } else {
                let with = timed_lookup(filtered, store, key)?;
                (with, timed_lookup(control, store, key)?)
            };
            pass.with_filter.push(with.ms);
            pass.control.push(without.ms);
            pass.walk.push(with.ms - without.ms);
            pass.filter_pages += with.filter_loads;
            pass.window_objects += with.loads - with.filter_loads;
            pass.control_filter_pages += without.filter_loads;
            *pass.answers.entry(with.answer).or_default() += 1;
        }
        Ok(pass)
    }

    fn pages_per_lookup(&self) -> f64 {
        self.filter_pages as f64 / self.with_filter.len().max(1) as f64
    }

    fn report(&self) -> Value {
        let lookups = self.with_filter.len().max(1) as f64;
        json!({
            "lookups": self.with_filter.len(),
            "answers_with_filter": self.answers,
            "filter_pages_read": self.filter_pages,
            "filter_pages_per_lookup": self.pages_per_lookup(),
            "window_objects_read_per_lookup": self.window_objects as f64 / lookups,
            "control_filter_pages_read": self.control_filter_pages,
            "lookup_with_filter": lookup_stats(&self.with_filter),
            "window_only_control": lookup_stats(&self.control),
            "walk_alone_paired_difference": lookup_stats(&self.walk),
        })
    }
}

/// The prefill read cold, then again with every page cached.
struct PrefillCosts {
    pages: u64,
    complete: bool,
    cold_ms: f64,
    revisit_ms: Vec<f64>,
    revisit_pages_read: Vec<u64>,
}

impl PrefillCosts {
    fn measure(
        filtered: ResourceState,
        at: SimTime,
        store: &MemoryStore,
        root: &str,
        revisits: usize,
    ) -> HostResult<Self> {
        let mut run = run_from_state(filtered, at, store)?;
        run.set_archive_object_cache_bytes(WARM_CACHE_BYTES);
        let handle = run
            .archive_object_cache()
            .ok_or("the restored run has no store attached")?;
        let first = prefill_resource_archive_filter_cache(&handle, root)?;
        let mut costs = Self {
            pages: first.pages_read,
            complete: first.complete,
            cold_ms: first.elapsed.as_secs_f64() * 1_000.0,
            revisit_ms: Vec::new(),
            revisit_pages_read: Vec::new(),
        };
        for _ in 0..revisits {
            let again = prefill_resource_archive_filter_cache(&handle, root)?;
            costs.revisit_ms.push(again.elapsed.as_secs_f64() * 1_000.0);
            costs.revisit_pages_read.push(again.pages_read);
        }
        drop(run);
        Ok(costs)
    }

    /// Microseconds per page, read cold (load, authenticate, decode, cache).
    fn cold_us_per_page(&self) -> Option<f64> {
        (self.pages > 0).then(|| self.cold_ms * 1_000.0 / self.pages as f64)
    }

    /// Microseconds per page, every page a cache hit; `None` unless the
    /// first prefill cached the whole filter and no revisit read a page.
    fn hit_us_per_page(&self) -> Option<f64> {
        if !self.complete || self.pages == 0 || self.revisit_pages_read.iter().any(|&p| p > 0) {
            return None;
        }
        median(&self.revisit_ms).map(|ms| ms * 1_000.0 / self.pages as f64)
    }

    fn report(&self) -> Value {
        json!({
            "how": "prefill_resource_archive_filter_cache on a fresh restore with the cache cap \
                    raised to hold the whole filter: once cold, then again with every page a \
                    cache hit (median of the revisits)",
            "cache_cap_bytes": WARM_CACHE_BYTES,
            "filter_pages": self.pages,
            "complete": self.complete,
            "cold_prefill_ms": self.cold_ms,
            "cold_us_per_page": self.cold_us_per_page(),
            "revisit_ms": self.revisit_ms,
            "revisit_pages_read": self.revisit_pages_read,
            "hit_us_per_page": self.hit_us_per_page(),
        })
    }
}

fn outcome_key(name: String) -> HostResult<ResourceTerminalRecordKeyV1> {
    Ok(ResourceTerminalRecordKeyV1::Outcome(
        ResourceOperationKey::new(name)?,
    ))
}

/// The derived warm and cold totals of one key set, beside the measured
/// cold walk.
fn derived_totals(pass: &LookupPass, costs: &PrefillCosts) -> Value {
    let pages = pass.filter_pages as f64;
    let warm = costs.hit_us_per_page().map(|us| us * pages / 1_000.0);
    json!({
        "filter_pages_walked": pass.filter_pages,
        "warm_total_ms_estimate": warm,
        "warm_per_lookup_ms_estimate": warm.map(|ms| ms / pass.with_filter.len().max(1) as f64),
        "cold_total_ms_estimate": costs.cold_us_per_page().map(|us| us * pages / 1_000.0),
        "cold_walk_alone_total_ms_measured": pass.walk.iter().sum::<f64>(),
    })
}

// ---------------------------------------------------------------------------
// The load record
// ---------------------------------------------------------------------------

/// The civil date of a day count since 1970-01-01 (H. Hinnant's algorithm).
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
    let seconds = since.as_secs() as i64;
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

/// `/proc/loadavg` on Linux; `None` elsewhere.
fn loadavg() -> Option<String> {
    if cfg!(target_os = "linux") {
        fs::read_to_string("/proc/loadavg")
            .ok()
            .map(|text| text.trim().to_owned())
    } else {
        None
    }
}

/// When a sample ran: its UTC start and end and, on Linux, `/proc/loadavg`
/// at both.
#[derive(Clone, Debug)]
struct Stamp {
    start_utc: String,
    end_utc: String,
    loadavg_start: Option<String>,
    loadavg_end: Option<String>,
}

/// A sample's start, for [`Stamp::end`].
struct Started(String, Option<String>);

impl Stamp {
    fn begin() -> Started {
        Started(utc_now(), loadavg())
    }

    fn end(started: Started) -> Self {
        Self {
            start_utc: started.0,
            end_utc: utc_now(),
            loadavg_start: started.1,
            loadavg_end: loadavg(),
        }
    }

    fn report(&self) -> Value {
        json!({
            "start_utc": self.start_utc,
            "end_utc": self.end_utc,
            "loadavg_start": self.loadavg_start,
            "loadavg_end": self.loadavg_end,
        })
    }
}

// ---------------------------------------------------------------------------
// Measurement 1, direct: the walk through the run's cache
// ---------------------------------------------------------------------------

fn cache_handle(run: &Canwu) -> HostResult<ArchiveObjectCacheHandle> {
    Ok(run
        .archive_object_cache()
        .ok_or("the restored run has no store attached")?)
}

/// One pass of diagnostic filter walks of `keys` in one scope (one
/// boundary's scope slot), each timed.
struct DirectPass {
    ms: Vec<f64>,
    filter_pages: u64,
    objects: u64,
    /// Filter pages below the root from the scope's held tree (W1).
    scope_hits: u64,
    /// Filter pages below the root from the object cache or the store.
    fetched: u64,
    /// Interior pages the scope held at the pass's end.
    scope_held: u64,
    /// Bytes the scope held at the pass's end: its peak, as a scope only
    /// grows.
    scope_bytes: u64,
    /// The scope's drop after the pass, as a boundary's end pays it.
    teardown_ms: f64,
    answers: BTreeMap<&'static str, u64>,
    stamp: Stamp,
}

impl DirectPass {
    fn run(
        handle: &ArchiveObjectCacheHandle,
        root: &str,
        keys: &[ResourceTerminalRecordKeyV1],
    ) -> HostResult<Self> {
        let scope = ResourceArchiveDiagnosticScope::new(handle);
        let started = Stamp::begin();
        let mut ms = Vec::with_capacity(keys.len());
        let (mut filter_pages, mut objects, mut scope_hits, mut fetched, mut scope_held) =
            (0, 0, 0, 0, 0);
        let mut scope_bytes = 0;
        let mut answers = BTreeMap::new();
        for key in keys {
            let clock = Instant::now();
            let read = diagnostic_resource_archive_filter_lookup(&scope, root, key)?;
            ms.push(milliseconds(clock));
            filter_pages += read.filter_pages_read;
            objects += read.objects_read;
            scope_hits += read.scope_filter_pages_hit;
            fetched += read.filter_pages_fetched;
            scope_held = read.scope_filter_pages_held;
            scope_bytes = read.scope_held_bytes;
            *answers
                .entry(if read.answer.is_some() {
                    "filtered"
                } else {
                    "absent"
                })
                .or_insert(0_u64) += 1;
        }
        let stamp = Stamp::end(started);
        let clock = Instant::now();
        drop(scope);
        let teardown_ms = milliseconds(clock);
        Ok(Self {
            ms,
            filter_pages,
            objects,
            scope_hits,
            fetched,
            scope_held,
            scope_bytes,
            teardown_ms,
            answers,
            stamp,
        })
    }

    fn total(&self) -> f64 {
        self.ms.iter().sum()
    }

    /// One line for the log: the pass's total beside what its scope held.
    fn line(&self, label: &str) {
        eprintln!(
            "    {label}: {:.2} ms for {} lookups, scope held {} B ({} interior pages), \
             teardown {:.3} ms",
            self.total(),
            self.ms.len(),
            self.scope_bytes,
            self.scope_held,
            self.teardown_ms
        );
    }

    fn report(&self) -> Value {
        json!({
            "lookups": self.ms.len(),
            "answers": self.answers,
            "filter_pages_read": self.filter_pages,
            "objects_read": self.objects,
            "scope_filter_pages_hit": self.scope_hits,
            "filter_pages_fetched": self.fetched,
            "scope_filter_pages_held_at_end": self.scope_held,
            "scope_held_bytes_peak": self.scope_bytes,
            "scope_teardown_ms": self.teardown_ms,
            "per_lookup": lookup_stats(&self.ms),
            "total_ms": self.total(),
            "when": self.stamp.report(),
        })
    }
}

/// The direct arms at one filter size.
struct DirectArms {
    cold: [DirectPass; 2],
    prefill: Value,
    after_prefill: [DirectPass; 2],
    priming: [DirectPass; 2],
    after_pass: [DirectPass; 2],
}

impl DirectArms {
    fn measure(
        setup: &WalkSetup<'_>,
        filtered: &ResourceState,
        root: &str,
        keys: [&[ResourceTerminalRecordKeyV1]; 2],
    ) -> HostResult<Self> {
        let restore = || -> HostResult<ArchiveObjectCacheHandle> {
            cache_handle(&run_from_state(filtered.clone(), setup.at, setup.store)?)
        };
        eprintln!("  direct: cold");
        let cold = [
            DirectPass::run(&restore()?, root, keys[0])?,
            DirectPass::run(&restore()?, root, keys[1])?,
        ];
        eprintln!("  direct: warm after the prefill");
        let handle = restore()?;
        let report = prefill_resource_archive_filter_cache(&handle, root)?;
        let prefill = json!({
            "ms": report.elapsed.as_secs_f64() * 1_000.0,
            "pages_read": report.pages_read,
            "bytes_cached": report.bytes_cached,
            "complete": report.complete,
            "cache_cap_bytes": handle.cache().cap_bytes(),
        });
        let after_prefill = [
            DirectPass::run(&handle, root, keys[0])?,
            DirectPass::run(&handle, root, keys[1])?,
        ];
        eprintln!("  direct: warm after one full pass");
        let handle = restore()?;
        let priming = [
            DirectPass::run(&handle, root, keys[0])?,
            DirectPass::run(&handle, root, keys[1])?,
        ];
        let after_pass = [
            DirectPass::run(&handle, root, keys[0])?,
            DirectPass::run(&handle, root, keys[1])?,
        ];
        for (set, name) in ["absent", "present"].into_iter().enumerate() {
            cold[set].line(&format!("cold, {name}"));
            after_prefill[set].line(&format!("warm after the prefill, {name}"));
            after_pass[set].line(&format!("warm after one pass, {name}"));
        }
        Ok(Self {
            cold,
            prefill,
            after_prefill,
            priming,
            after_pass,
        })
    }

    fn report(&self, set: usize) -> Value {
        json!({
            "cold": self.cold[set].report(),
            "warm_after_prefill": self.after_prefill[set].report(),
            "priming_pass": self.priming[set].report(),
            "warm_after_one_pass": self.after_pass[set].report(),
        })
    }
}

/// What every filter size of measurement 1 shares.
struct WalkSetup<'a> {
    store: &'a MemoryStore,
    at: SimTime,
    state: &'a ResourceState,
    real_keys: u64,
    lookups: usize,
    prefill_revisits: usize,
    /// Host pass 2 and the file store too (`walk`), or host pass 1 only
    /// (`walk-direct`).
    host_arms: bool,
    file_store: bool,
}

/// Measurement 1 at one filter size.
#[allow(clippy::too_many_lines)]
fn walk_case(setup: &WalkSetup<'_>, filter: &InflatedFilter) -> HostResult<Value> {
    let (store, lookups) = (setup.store, setup.lookups);
    let root = filter.root.clone().ok_or("the filter is empty")?;
    let filtered = with_filter(setup.state.clone(), filter.root.clone(), filter.count)?;
    let control = with_filter(setup.state.clone(), None, 0)?;
    let absent: Vec<_> = (0..lookups)
        .map(|index| outcome_key(format!("profile:absent:{index}")))
        .collect::<HostResult<_>>()?;
    // Keys `inflate_filter` added: `profile:filtered:<i>` for i from the
    // real filter's count up to the filter's, spread evenly.
    let synthetic = filter.count.saturating_sub(setup.real_keys).max(1);
    let present: Vec<_> = (0..lookups as u64)
        .map(|index| {
            outcome_key(format!(
                "profile:filtered:{}",
                setup.real_keys + synthetic * index / lookups as u64
            ))
        })
        .collect::<HostResult<_>>()?;

    eprintln!("  host path, in-memory store");
    let absent_1 = LookupPass::run(&filtered, &control, store, &absent)?;
    let present_1 = LookupPass::run(&filtered, &control, store, &present)?;
    let (absent_2, present_2) = if setup.host_arms {
        (
            Some(LookupPass::run(&filtered, &control, store, &absent)?),
            Some(LookupPass::run(&filtered, &control, store, &present)?),
        )
    } else {
        (None, None)
    };

    let direct = DirectArms::measure(setup, &filtered, &root, [&absent, &present])?;

    eprintln!("  prefill costs (derived warm figure)");
    let costs = PrefillCosts::measure(
        filtered.clone(),
        setup.at,
        store,
        &root,
        setup.prefill_revisits,
    )?;

    let file = if setup.host_arms && setup.file_store {
        eprintln!("  file store");
        let dir = env::temp_dir().join(format!(
            "canwu-resource-owed-profile-{}-{}",
            std::process::id(),
            filter.count
        ));
        let pages =
            live_resource_archive_filter_pages(&filtered, store, std::iter::empty::<&str>())?;
        let mirrored = FileStore::mirror(store, &dir, &pages)?;
        let absent_1 = LookupPass::run(&filtered, &control, &mirrored, &absent)?;
        let absent_2 = LookupPass::run(&filtered, &control, &mirrored, &absent)?;
        let present_1 = LookupPass::run(&filtered, &control, &mirrored, &present)?;
        drop(mirrored);
        let _ = fs::remove_dir_all(&dir);
        Some(json!({
            "read_path": "archived_resource_terminal_record through StoreFilterPages over a \
                          store that reads each object from its own file (the window's \
                          objects and the live filter pages, written just before the passes)",
            "filter_pages_mirrored": pages.len(),
            "absent": { "pass_1": absent_1.report(), "pass_2": absent_2.report() },
            "present": { "pass_1": present_1.report() },
        }))
    } else {
        None
    };

    let absent_derived = derived_totals(&absent_1, &costs);
    let present_derived = derived_totals(&present_1, &costs);
    let up_to_1e6 = filter.count <= 1_100_000;
    let mut lines = Vec::new();
    for (set, name) in ["absent", "present"].into_iter().enumerate() {
        for (arm, pass) in [
            ("after the prefill", &direct.after_prefill[set]),
            ("after one full pass", &direct.after_pass[set]),
        ] {
            let warm = pass.total();
            if warm <= WALK_LINE_MS {
                continue;
            }
            let ordered = sorted(&pass.ms);
            let detail = format!(
                "p50 {:.4} ms, p99 {:.4} ms, {} filter pages read",
                percentile(&ordered, 0.5).unwrap_or(f64::NAN),
                percentile(&ordered, 0.99).unwrap_or(f64::NAN),
                pass.filter_pages
            );
            lines.push(if up_to_1e6 {
                format!(
                    "STOP: the warm filter walk (direct, {arm}) of {lookups} {name} keys is \
                     {warm:.2} ms at {} keys ({detail}), over the {WALK_LINE_MS} ms line",
                    filter.count
                )
            } else {
                format!(
                    "(no STOP at 3·10^6) the warm filter walk (direct, {arm}) of {lookups} \
                     {name} keys is {warm:.2} ms at {} keys ({detail}), over the \
                     {WALK_LINE_MS} ms line",
                    filter.count
                )
            });
        }
    }
    let derived_lines: Vec<String> = [("absent", &absent_derived), ("present", &present_derived)]
        .into_iter()
        .filter_map(|(name, derived)| {
            derived["warm_total_ms_estimate"]
                .as_f64()
                .filter(|warm| *warm > WALK_LINE_MS)
                .map(|warm| {
                    format!(
                        "derived (not for CM Design): the warm walk of {lookups} {name} keys \
                         estimates {warm:.2} ms at {} keys",
                        filter.count
                    )
                })
        })
        .collect();
    for line in &lines {
        eprintln!("  to_cm_design: {line}");
    }
    Ok(json!({
        "filter_keys": filter.count,
        "filter_build_ms": filter.build_ms,
        "filter_pages_written": filter.pages_written,
        "lookups": lookups,
        "read_paths": {
            "host_store": "archived_resource_terminal_record (the host form of \
                           lookup_terminal_record): the window through the store, then \
                           find_filter_entry through StoreFilterPages, every page loaded, \
                           authenticated and decoded from the store, nothing cached: the cold \
                           walk on every pass",
            "walk_alone": "per key, the lookup on the root with the filter minus the same \
                           lookup on a control root with no filter root (same cut and window)",
            "direct": "diagnostic_resource_archive_filter_lookup: the boundary's page source \
                       (ScopedFilterPages), root once per scope through the run's provider \
                       into the scope slot, pages below from the run's object cache (default \
                       cap), read through the provider and inserted on a miss; one scope a \
                       pass",
            "derived_warm": "pages walked (host pass 1) times the per-page time of a \
                             prefill revisit in which every page is a cache hit",
        },
        "absent": {
            "host_store_pass_1": absent_1.report(),
            "host_store_pass_2": absent_2.as_ref().map(LookupPass::report),
            "direct": direct.report(0),
            "derived": absent_derived,
        },
        "present": {
            "host_store_pass_1": present_1.report(),
            "host_store_pass_2": present_2.as_ref().map(LookupPass::report),
            "direct": direct.report(1),
            "derived": present_derived,
        },
        "direct_prefill": direct.prefill,
        "derived_from_prefill": costs.report(),
        "file_store": file,
        "warm_cm_design_line_ms": WALK_LINE_MS,
        "derived_lines": derived_lines,
        "to_cm_design": lines,
    }))
}

// ---------------------------------------------------------------------------
// Measurement 2: the boundary's base
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Kind {
    Rejected,
    Accepted,
}

impl Kind {
    const fn label(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::Accepted => "accepted",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Arm {
    horizon: bool,
    kind: Kind,
}

impl Arm {
    fn label(self) -> String {
        format!(
            "horizon_{}_{}",
            if self.horizon { "on" } else { "off" },
            self.kind.label()
        )
    }
}

const ARMS: [Arm; 4] = [
    Arm {
        horizon: true,
        kind: Kind::Rejected,
    },
    Arm {
        horizon: false,
        kind: Kind::Rejected,
    },
    Arm {
        horizon: true,
        kind: Kind::Accepted,
    },
    Arm {
        horizon: false,
        kind: Kind::Accepted,
    },
];

/// One measured boundary.
struct BoundarySample {
    enqueue_ms: f64,
    settle_ms: f64,
    profile_ms: Option<f64>,
    applied: usize,
    rejected: usize,
    unsettled: usize,
    /// Profile components in ms: each plugin handler (by plugin, name and
    /// phase) and each engine phase.
    components: BTreeMap<String, f64>,
    /// From the first enqueue to the end of the settle.
    stamp: Stamp,
    /// The most the boundary's archive scope held, in bytes (this thread's
    /// scope peak across the settle).
    scope_peak_bytes: u64,
}

fn profile_components(profile: &BoundaryProfile) -> BTreeMap<String, f64> {
    let mut components = BTreeMap::new();
    for handler in &profile.handlers {
        let phase = handler
            .phase
            .as_ref()
            .map_or_else(|| "admission".to_owned(), |phase| format!("{phase:?}"));
        *components
            .entry(format!(
                "handler {} / {} ({phase})",
                handler.plugin, handler.name
            ))
            .or_insert(0.0) += handler.elapsed_micros as f64 / 1_000.0;
    }
    for engine in &profile.engine {
        *components
            .entry(format!("engine {:?}", engine.phase))
            .or_insert(0.0) += engine.elapsed_micros as f64 / 1_000.0;
    }
    components
}

/// Settles one boundary of `passes` allocation passes on a fresh fork of
/// `run`, with the boundary profile on.
fn boundary_sample(run: &Canwu, arm: Arm, passes: usize, tag: &str) -> HostResult<BoundarySample> {
    let mut fork = run.fork();
    fork.set_boundary_profiling(true);
    let at = fork.time() + SimDuration::minutes(1);
    let (_, root) = resource_state(&fork)?.ok_or("the resource root is missing")?;
    let revision = root.state_revision.get();
    drop(root);
    let keys = (0..passes)
        .map(|index| ResourceOperationKey::new(format!("profile:owed:{tag}:{index}")))
        .collect::<Result<Vec<_>, _>>()?;
    let when = Stamp::begin();
    let started = Instant::now();
    for (index, key) in keys.iter().enumerate() {
        let (requester, expected) = match arm.kind {
            Kind::Rejected => (pass_requester(), revision),
            Kind::Accepted => (accepted_requester(index), revision + index as u64),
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
    let enqueue_ms = milliseconds(started);
    diagnostic_reset_resource_archive_scope_peak();
    let started = Instant::now();
    fork.settle_boundary(BoundaryRequest::at(at))?;
    let settle_ms = milliseconds(started);
    let scope_peak_bytes = diagnostic_resource_archive_scope_bytes().peak;
    let stamp = Stamp::end(when);
    let profile = fork.take_boundary_profiles().profiles.pop();
    let (_, root) = resource_state(&fork)?.ok_or("the resource root is missing")?;
    let mut sample = BoundarySample {
        enqueue_ms,
        settle_ms,
        profile_ms: profile
            .as_ref()
            .map(|profile| profile.total_micros as f64 / 1_000.0),
        applied: 0,
        rejected: 0,
        unsettled: 0,
        components: profile.as_ref().map(profile_components).unwrap_or_default(),
        stamp,
        scope_peak_bytes,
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

/// The restored runs of measurement 2.
struct BoundaryRuns {
    rejected: BTreeMap<bool, Canwu>,
    accepted: BTreeMap<(bool, usize), Canwu>,
}

impl BoundaryRuns {
    fn run(&self, arm: Arm, passes: usize) -> HostResult<&Canwu> {
        let run = match arm.kind {
            Kind::Rejected => self.rejected.get(&arm.horizon),
            Kind::Accepted => self.accepted.get(&(arm.horizon, passes)),
        };
        Ok(run.ok_or("a measured arm has no restored run")?)
    }
}

/// Medians of each profile component over samples, largest first.
fn component_medians(samples: &[BoundarySample]) -> Vec<(String, f64)> {
    let mut by_name: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for sample in samples {
        for (name, ms) in &sample.components {
            by_name.entry(name).or_default().push(*ms);
        }
    }
    let mut medians: Vec<(String, f64)> = by_name
        .into_iter()
        .filter_map(|(name, values)| median(&values).map(|ms| (name.to_owned(), ms)))
        .collect();
    medians.sort_by(|left, right| right.1.total_cmp(&left.1));
    medians
}

/// Measurement 2.
#[allow(clippy::too_many_lines)]
fn boundary_measurement(
    on: (&ResourceState, &MemoryStore, SimTime),
    off: (&ResourceState, &MemoryStore, SimTime),
    pass_sizes: &[usize],
    samples_per_arm: usize,
) -> HostResult<Value> {
    let people = pass_sizes.iter().copied().max().unwrap_or(0);
    let mut runs = BoundaryRuns {
        rejected: BTreeMap::new(),
        accepted: BTreeMap::new(),
    };
    for (horizon, (state, store, at)) in [(true, on), (false, off)] {
        let base = if horizon {
            with_filter(state.clone(), None, 0)?
        } else {
            state.clone()
        };
        let provider = Arc::new(store.clone());
        runs.rejected.insert(
            horizon,
            run_from_state_with_people(base.clone(), at, provider.clone(), people)?,
        );
        for &passes in pass_sizes {
            let accepted = with_accepted_demands(base.clone(), passes, at)?;
            runs.accepted.insert(
                (horizon, passes),
                run_from_state_with_people(accepted, at, provider.clone(), people)?,
            );
        }
    }

    let first = pass_sizes.first().copied().ok_or("no pass sizes")?;
    eprintln!("  warm-up");
    for arm in ARMS {
        boundary_sample(runs.run(arm, first)?, arm, first, "warmup")?;
    }
    let mut samples: BTreeMap<(Arm, usize), Vec<BoundarySample>> = BTreeMap::new();
    for round in 0..samples_per_arm {
        eprintln!("  round {}/{}", round + 1, samples_per_arm);
        for &passes in pass_sizes {
            for offset in 0..ARMS.len() {
                let arm = ARMS[(offset + round) % ARMS.len()];
                let tag = format!("{}:{passes}:{round}", arm.label());
                let sample = boundary_sample(runs.run(arm, passes)?, arm, passes, &tag)?;
                samples.entry((arm, passes)).or_default().push(sample);
            }
        }
    }
    drop(runs);

    let mut warnings = Vec::new();
    let mut arms = serde_json::Map::new();
    let mut settle_medians: BTreeMap<(Arm, usize), f64> = BTreeMap::new();
    let mut resource_medians: BTreeMap<(Arm, usize), f64> = BTreeMap::new();
    let mut accepted_valid = true;
    for arm in ARMS {
        let mut sizes = Vec::new();
        let mut points = Vec::new();
        for &passes in pass_sizes {
            let list = samples.get(&(arm, passes)).map_or(&[][..], Vec::as_slice);
            let settle: Vec<f64> = list.iter().map(|sample| sample.settle_ms).collect();
            let enqueue: Vec<f64> = list.iter().map(|sample| sample.enqueue_ms).collect();
            let profile: Vec<f64> = list.iter().filter_map(|sample| sample.profile_ms).collect();
            let resource: Vec<f64> = list
                .iter()
                .map(|sample| {
                    sample
                        .components
                        .iter()
                        .filter(|(name, _)| name.starts_with("handler canwu-resource /"))
                        .map(|(_, ms)| ms)
                        .sum()
                })
                .collect();
            let applied: Vec<usize> = list.iter().map(|sample| sample.applied).collect();
            let rejected: Vec<usize> = list.iter().map(|sample| sample.rejected).collect();
            let unsettled: Vec<usize> = list.iter().map(|sample| sample.unsettled).collect();
            if arm.kind == Kind::Accepted && applied.iter().any(|&count| count != passes) {
                accepted_valid = false;
                warnings.push(format!(
                    "{} at {passes} passes: applied {applied:?} of {passes}; the accepted arm \
                     did not apply every pass",
                    arm.label()
                ));
            }
            if arm.kind == Kind::Rejected && applied.iter().any(|&count| count > 0) {
                warnings.push(format!(
                    "{} at {passes} passes: applied {applied:?}; a rejected pass applied",
                    arm.label()
                ));
            }
            if let Some(value) = median(&settle) {
                settle_medians.insert((arm, passes), value);
                points.push((passes as f64, value));
            }
            if let Some(value) = median(&resource) {
                resource_medians.insert((arm, passes), value);
            }
            let components: Vec<Value> = component_medians(list)
                .into_iter()
                .map(|(name, ms)| json!({ "component": name, "median_ms": ms }))
                .collect();
            sizes.push(json!({
                "passes": passes,
                "settle_boundary": spread(&settle),
                "enqueue": spread(&enqueue),
                "profile_total": spread(&profile),
                "resource_plugin_handlers": spread(&resource),
                "applied_per_sample": applied,
                "rejected_per_sample": rejected,
                "unsettled_per_sample": unsettled,
                "profile_components": components,
                "per_sample": list
                    .iter()
                    .map(|sample| json!({
                        "settle_ms": sample.settle_ms,
                        "enqueue_ms": sample.enqueue_ms,
                        "scope_peak_bytes": sample.scope_peak_bytes,
                        "when": sample.stamp.report(),
                    }))
                    .collect::<Vec<_>>(),
            }));
        }
        let fitted = fit(&points);
        arms.insert(
            arm.label(),
            json!({
                "horizon": arm.horizon,
                "passes_kind": arm.kind.label(),
                "sizes": sizes,
                "fit_of_median_settle": fitted.map(|(fixed, per_pass)| json!({
                    "fixed_ms": fixed,
                    "per_pass_ms": per_pass,
                })),
            }),
        );
    }

    // The horizon's cost: horizon on minus horizon off, median, per kind and
    // size.
    let mut costs = Vec::new();
    let mut lines = Vec::new();
    for kind in [Kind::Rejected, Kind::Accepted] {
        let on_arm = Arm {
            horizon: true,
            kind,
        };
        let off_arm = Arm {
            horizon: false,
            kind,
        };
        for &passes in pass_sizes {
            let (Some(on_ms), Some(off_ms)) = (
                settle_medians.get(&(on_arm, passes)),
                settle_medians.get(&(off_arm, passes)),
            ) else {
                continue;
            };
            let added = on_ms - off_ms;
            let resource_added = match (
                resource_medians.get(&(on_arm, passes)),
                resource_medians.get(&(off_arm, passes)),
            ) {
                (Some(on), Some(off)) => Some(on - off),
                _ => None,
            };
            let quartiles = |arm: Arm| {
                let list = samples.get(&(arm, passes)).map_or(&[][..], Vec::as_slice);
                let ordered = sorted(&list.iter().map(|s| s.settle_ms).collect::<Vec<_>>());
                (
                    percentile(&ordered, 0.25).unwrap_or(f64::NAN),
                    percentile(&ordered, 0.75).unwrap_or(f64::NAN),
                )
            };
            let (on_p25, on_p75) = quartiles(on_arm);
            let (off_p25, off_p75) = quartiles(off_arm);
            costs.push(json!({
                "passes_kind": kind.label(),
                "passes": passes,
                "horizon_on_median_ms": on_ms,
                "horizon_off_median_ms": off_ms,
                "added_by_horizon_ms": added,
                "added_scaled_to_2048_passes_ms": added * 2_048.0 / passes as f64,
                "resource_plugin_handlers_added_ms": resource_added,
                "horizon_on_p25_p75_ms": [on_p25, on_p75],
                "horizon_off_p25_p75_ms": [off_p25, off_p75],
            }));
            let counts = kind == Kind::Rejected || accepted_valid;
            // A STOP needs the median difference over the line and the
            // interquartile ranges apart (the horizon-on p25 above the
            // horizon-off p75); with overlapping ranges the difference is
            // printed as noise, not a STOP.
            let separated = on_p25 > off_p75;
            if counts && added > BOUNDARY_LINE_MS {
                let verdict = if separated {
                    "STOP (0.32.1 item)"
                } else {
                    "(no STOP: the p25–p75 ranges overlap)"
                };
                lines.push(format!(
                    "{verdict}: horizon on with an empty filter adds {added:.1} ms to a \
                     boundary of {passes} {} passes over horizon off (medians {on_ms:.1} vs \
                     {off_ms:.1} ms; p25–p75 {on_p25:.1}–{on_p75:.1} vs {off_p25:.1}–\
                     {off_p75:.1} ms; resource plugin handlers {}), over the {BOUNDARY_LINE_MS} \
                     ms line",
                    kind.label(),
                    resource_added.map_or_else(|| "n/a".to_owned(), |ms| format!("{ms:+.1} ms")),
                ));
            }
        }
    }

    // Where the base goes: the largest components of the base boundary
    // (horizon on, rejected, the largest size), and whether its fit is
    // mostly fixed or mostly per pass.
    let base_arm = ARMS[0];
    let largest = pass_sizes.iter().copied().max().unwrap_or(first);
    let base_list = samples
        .get(&(base_arm, largest))
        .map_or(&[][..], Vec::as_slice);
    let base_median = settle_medians.get(&(base_arm, largest)).copied();
    let top = component_medians(base_list);
    let base_fit = fit(&pass_sizes
        .iter()
        .filter_map(|&passes| {
            settle_medians
                .get(&(base_arm, passes))
                .map(|ms| (passes as f64, *ms))
        })
        .collect::<Vec<_>>());
    let profile_total = median(
        &base_list
            .iter()
            .filter_map(|sample| sample.profile_ms)
            .collect::<Vec<_>>(),
    );
    let base_goes = match (top.first(), base_median, base_fit, profile_total) {
        (Some((name, ms)), Some(base), Some((fixed, per_pass)), Some(total)) => {
            let per_pass_share = per_pass * largest as f64 / base.max(f64::MIN_POSITIVE);
            format!(
                "{} work: {name} takes {ms:.0} ms ({:.0}% of the profiled {total:.0} ms) of the \
                 {base:.0} ms base at {largest} rejected passes; fit {fixed:.1} ms fixed + \
                 {:.3} ms a pass",
                if per_pass_share >= 0.5 {
                    "per-pass"
                } else {
                    "fixed per-boundary"
                },
                100.0 * ms / total.max(f64::MIN_POSITIVE),
                per_pass,
            )
        }
        _ => "not enough samples to name it".to_owned(),
    };
    for line in &lines {
        eprintln!("  to_cm_design: {line}");
    }
    eprintln!("  the base goes to: {base_goes}");
    Ok(json!({
        "how": {
            "horizon_on": "the base run's root with an empty filter (same cut), restored",
            "horizon_off": "a run activated without ResourceLimitsV1::archive_horizon, driven \
                            through the same days with the same workload (ordinary commits \
                            only): the same archived records, all in its window; restored",
            "rejected": "passes of a requester that owns no demand, all naming the state \
                         revision before the boundary (as test 25)",
            "accepted": "a stock account and one open Pooled demand of 1 for each of N \
                         requesters; pass i is requester i's and names the revision it \
                         settles at",
            "samples": "each on a fresh fork of its arm's restore; arms alternate, their \
                        order rotating each round; one unrecorded warm-up sample an arm",
            "split": "the kernel's boundary profile (set_boundary_profiling): each plugin \
                      handler and each engine phase; enqueue and settle_boundary timed apart",
            "persons_in_every_run": people,
        },
        "samples_per_arm_and_size": samples_per_arm,
        "arms": arms,
        "horizon_cost": costs,
        "accepted_arm_valid": accepted_valid,
        "base_largest_components": top
            .iter()
            .take(8)
            .map(|(name, ms)| json!({ "component": name, "median_ms": ms }))
            .collect::<Vec<_>>(),
        "where_the_base_goes": base_goes,
        "cm_design_line_ms": BOUNDARY_LINE_MS,
        "warnings": warnings,
        "to_cm_design": lines,
    }))
}

// ---------------------------------------------------------------------------
// Measurement 2, direct: the per-pass duplicate check
// ---------------------------------------------------------------------------

/// One arm of the per-pass duplicate check: its restore's root and cache
/// handle, and what each round measured.
struct DuplicateArm {
    horizon: bool,
    root: ResourceState,
    handle: ArchiveObjectCacheHandle,
    totals: Vec<f64>,
    per_key: Vec<f64>,
    rounds: Vec<Value>,
    not_absent: u64,
    filter_pages: u64,
    /// Each recorded round's scope peak, in bytes.
    scope_bytes: Vec<f64>,
    /// Each recorded round's scope drop, in ms.
    teardowns: Vec<f64>,
}

impl DuplicateArm {
    fn new(
        horizon: bool,
        state: &ResourceState,
        store: &MemoryStore,
        at: SimTime,
    ) -> HostResult<Self> {
        let base = if horizon {
            with_filter(state.clone(), None, 0)?
        } else {
            state.clone()
        };
        let run = run_from_state(base, at, store)?;
        let (_, root) = resource_state(&run)?.ok_or("the resource root is missing")?;
        Ok(Self {
            horizon,
            root,
            handle: cache_handle(&run)?,
            totals: Vec::new(),
            per_key: Vec::new(),
            rounds: Vec::new(),
            not_absent: 0,
            filter_pages: 0,
            scope_bytes: Vec::new(),
            teardowns: Vec::new(),
        })
    }

    /// One round: the duplicate check of every key in one scope (one
    /// boundary). Returns its total, in ms.
    fn round(&mut self, keys: &[ResourceOperationKey], record: bool) -> HostResult<f64> {
        let scope = ResourceArchiveDiagnosticScope::new(&self.handle);
        let started = Stamp::begin();
        let mut times = Vec::with_capacity(keys.len());
        let mut scope_bytes = 0;
        let (mut not_absent, mut filter_pages, mut objects) = (0, 0, 0);
        let (mut window_objects, mut window_hits, mut filter_hits) = (0, 0, 0);
        for key in keys {
            let clock = Instant::now();
            let read = diagnostic_resource_duplicate_check(&scope, &self.root, key)?;
            times.push(milliseconds(clock));
            if !matches!(read.answer, ArchivedRecordV1::Absent) {
                not_absent += 1;
            }
            filter_pages += read.filter_pages_read;
            objects += read.objects_read;
            window_objects += read.window_objects_read;
            window_hits += read.scope_window_pages_hit;
            filter_hits += read.scope_filter_pages_hit;
            scope_bytes = read.scope_held_bytes;
        }
        let stamp = Stamp::end(started);
        let clock = Instant::now();
        drop(scope);
        let teardown_ms = milliseconds(clock);
        let total: f64 = times.iter().sum();
        if record {
            self.totals.push(total);
            self.rounds.push(json!({
                "total_ms": total,
                "objects_read": objects,
                "filter_pages_read": filter_pages,
                "window_objects_read": window_objects,
                "scope_window_pages_hit": window_hits,
                "scope_filter_pages_hit": filter_hits,
                "scope_held_bytes_peak": scope_bytes,
                "scope_teardown_ms": teardown_ms,
                "when": stamp.report(),
            }));
            self.scope_bytes.push(scope_bytes as f64);
            self.teardowns.push(teardown_ms);
            self.per_key.extend(times);
            self.not_absent += not_absent;
            self.filter_pages += filter_pages;
        }
        Ok(total)
    }

    fn report(&self) -> Value {
        json!({
            "horizon": self.horizon,
            "round_totals": spread(&self.totals),
            "per_key_all_rounds": lookup_stats(&self.per_key),
            "answers_not_absent": self.not_absent,
            "filter_pages_read": self.filter_pages,
            "scope_held_bytes_peak": spread(&self.scope_bytes),
            "scope_teardown_ms": spread(&self.teardowns),
            "rounds": self.rounds,
        })
    }
}

/// The per-pass duplicate check, horizon on with an empty filter against
/// horizon off.
fn duplicate_check_measurement(
    on: (&ResourceState, &MemoryStore, SimTime),
    off: (&ResourceState, &MemoryStore, SimTime),
    keys: usize,
    rounds: usize,
) -> HostResult<Value> {
    let mut arms = [
        DuplicateArm::new(true, on.0, on.1, on.2)?,
        DuplicateArm::new(false, off.0, off.1, off.2)?,
    ];
    let keys_of = |round: &str| -> HostResult<Vec<ResourceOperationKey>> {
        Ok((0..keys)
            .map(|index| ResourceOperationKey::new(format!("profile:duplicate:{round}:{index}")))
            .collect::<Result<Vec<_>, _>>()?)
    };
    eprintln!("  warm-up");
    let warmup = keys_of("warmup")?;
    for arm in &mut arms {
        arm.round(&warmup, false)?;
    }
    let mut paired = Vec::with_capacity(rounds);
    for round in 0..rounds {
        let round_keys = keys_of(&round.to_string())?;
        let order = if round % 2 == 0 { [0, 1] } else { [1, 0] };
        let mut totals = [0.0; 2];
        for index in order {
            totals[index] = arms[index].round(&round_keys, true)?;
        }
        paired.push(totals[0] - totals[1]);
    }
    let on_median = median(&arms[0].totals);
    let off_median = median(&arms[1].totals);
    let paired_median = median(&paired);
    let scale = 2_048.0 / keys.max(1) as f64;
    let added_2048 = paired_median.map(|ms| ms * scale);
    let mut lines = Vec::new();
    let mut warnings = Vec::new();
    for arm in &arms {
        if arm.not_absent > 0 {
            warnings.push(format!(
                "horizon {}: {} fresh keys did not answer Absent",
                if arm.horizon { "on" } else { "off" },
                arm.not_absent
            ));
        }
    }
    if let Some(added) = added_2048
        && added > BOUNDARY_LINE_MS
    {
        lines.push(format!(
            "STOP (0.32.1 item): the per-pass duplicate check with the horizon on and an empty \
             filter adds {added:.2} ms per 2,048 passes over horizon off (paired median over \
             {rounds} rounds of {keys} keys: {:.3} ms; arm medians {:.3} vs {:.3} ms), over \
             the {BOUNDARY_LINE_MS} ms line",
            paired_median.unwrap_or(f64::NAN),
            on_median.unwrap_or(f64::NAN),
            off_median.unwrap_or(f64::NAN),
        ));
    }
    for line in &lines {
        eprintln!("  to_cm_design: {line}");
    }
    Ok(json!({
        "how": "diagnostic_resource_duplicate_check (the archive part of the duplicate check a \
                boundary runs per pass: window read, then, behind a cut, the filter walk) over \
                fresh keys, one scope slot a round, on a restore with the horizon on and an \
                empty filter and on the horizon-off restore; arms alternate each round after \
                one unrecorded warm-up round each",
        "keys_per_round": keys,
        "rounds": rounds,
        "horizon_on": arms[0].report(),
        "horizon_off": arms[1].report(),
        "paired_on_minus_off_ms": spread(&paired),
        "added_by_horizon_median_ms": paired_median,
        "added_per_2048_passes_ms": added_2048,
        "cm_design_line_ms": BOUNDARY_LINE_MS,
        "warnings": warnings,
        "to_cm_design": lines,
    }))
}

// ---------------------------------------------------------------------------
// Driver
// ---------------------------------------------------------------------------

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
    part: String,
    machine: String,
    recorded_on: String,
    output: Option<PathBuf>,
    file_store: bool,
    samples: Option<usize>,
    sizes: Option<Vec<usize>>,
    filter_sizes: Option<Vec<u64>>,
}

/// The parts `--part` runs.
const PARTS: [&str; 6] = [
    "all",
    "both",
    "walk",
    "walk-direct",
    "boundary",
    "duplicate-check",
];

fn options() -> Result<Options, Box<dyn std::error::Error>> {
    let mut options = Options {
        preset: "smoke".to_owned(),
        part: "all".to_owned(),
        machine: "local-machine".to_owned(),
        recorded_on: "unspecified".to_owned(),
        output: None,
        file_store: false,
        samples: None,
        sizes: None,
        filter_sizes: None,
    };
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| arguments.next().ok_or(format!("{name} requires a value"));
        match argument.as_str() {
            "--preset" => options.preset = value("--preset")?,
            "--part" => options.part = value("--part")?,
            "--machine" => options.machine = value("--machine")?,
            "--recorded-on" => options.recorded_on = value("--recorded-on")?,
            "--output" => options.output = Some(PathBuf::from(value("--output")?)),
            "--file-store" => options.file_store = true,
            "--samples" => options.samples = Some(value("--samples")?.parse()?),
            "--sizes" => {
                options.sizes = Some(
                    value("--sizes")?
                        .split(',')
                        .map(|size| size.trim().parse::<usize>())
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
            "--filter-sizes" => {
                options.filter_sizes = Some(
                    value("--filter-sizes")?
                        .split(',')
                        .map(|size| size.trim().parse::<u64>())
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
            "--help" | "-h" => {
                println!(
                    "Canwu resource owed profile (G-140: the filter walk alone, the boundary's base)\n\n\
                     --preset smoke|full\n\
                     --part all|walk|walk-direct|boundary|duplicate-check   (both = all)\n\
                     --samples N        boundary samples an arm and size, and duplicate-check rounds\n\
                     --sizes 256,512    boundary pass sizes\n\
                     --filter-sizes 100000,1000000   walk filter key counts, ascending\n\
                     --file-store       also look up from a store that reads files (walk)\n\
                     --machine LABEL --recorded-on DATE --output PATH"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unsupported argument: {other}").into()),
        }
    }
    if !PARTS.contains(&options.part.as_str()) {
        return Err(format!("unsupported part: {}", options.part).into());
    }
    if options.samples == Some(0)
        || options
            .sizes
            .as_ref()
            .is_some_and(|sizes| sizes.is_empty() || sizes.contains(&0))
    {
        return Err("--samples and --sizes must be positive".into());
    }
    if options.filter_sizes.as_ref().is_some_and(|sizes| {
        sizes.is_empty() || sizes.contains(&0) || sizes.windows(2).any(|pair| pair[0] >= pair[1])
    }) {
        return Err("--filter-sizes must be positive and strictly ascending".into());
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

/// The `to_cm_design` lines of a report, if it has any.
fn lines_of(report: Option<&Value>) -> Vec<Value> {
    report
        .and_then(|report| report["to_cm_design"].as_array())
        .cloned()
        .unwrap_or_default()
}

#[allow(clippy::too_many_lines)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = options()?;
    let preset = match options.preset.as_str() {
        "smoke" => &SMOKE,
        "full" => &FULL,
        other => return Err(format!("unsupported preset: {other}").into()),
    };
    let all = matches!(options.part.as_str(), "all" | "both");
    let walk = all || options.part == "walk" || options.part == "walk-direct";
    let boundary = all || options.part == "boundary";
    let duplicate = all || options.part == "duplicate-check";
    let pass_sizes: Vec<usize> = options
        .sizes
        .clone()
        .unwrap_or_else(|| preset.passes.to_vec());
    let samples = options.samples.unwrap_or(preset.samples);
    let duplicate_rounds = options.samples.unwrap_or(preset.duplicate_rounds);
    let started = Instant::now();
    let started_utc = utc_now();

    // Test 25's base run: H of one month, 600 rejected operations a month,
    // the suggested budget, until a cut has moved and its prune pass ended.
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
    let at = base.run.time();

    // Both parts of measurement 2 run before measurement 1 inflates the
    // store.
    let (boundary_report, duplicate_report, off_run) = if boundary || duplicate {
        eprintln!("driving the horizon-off run through the same days");
        let mut off_config = config;
        off_config.horizon = false;
        off_config.advances = false;
        let mut off = Host::new(off_config)?;
        off.run_months(base.month())?;
        let off_state = off.state()?;
        let off_at = off.run.time();
        let on = (&state, &base.store, at);
        let off_arm = (&off_state, &off.store, off_at);
        let boundary_report = if boundary {
            eprintln!("measurement 2: the boundary's base");
            Some(boundary_measurement(on, off_arm, &pass_sizes, samples)?)
        } else {
            None
        };
        let duplicate_report = if duplicate {
            eprintln!("measurement 2: the per-pass duplicate check");
            Some(duplicate_check_measurement(
                on,
                off_arm,
                preset.lookups,
                duplicate_rounds,
            )?)
        } else {
            None
        };
        let off_run = json!({
            "config": off_config.describe(),
            "days": off.day,
            "time_matches_horizon_on": off_at == at,
            "archive_head_archived_record_count": off_state.archive_head.archived_record_count,
        });
        (boundary_report, duplicate_report, Some(off_run))
    } else {
        (None, None, None)
    };

    let walk_report = if walk {
        eprintln!("measurement 1: the filter walk alone");
        let request_digest = template_request_digest()?;
        let setup = WalkSetup {
            store: &base.store,
            at,
            state: &state,
            real_keys: horizon.filter_count,
            lookups: preset.lookups,
            prefill_revisits: preset.prefill_revisits,
            host_arms: options.part != "walk-direct",
            file_store: options.file_store,
        };
        let filter_sizes: Vec<u64> = options
            .filter_sizes
            .clone()
            .unwrap_or_else(|| preset.filter_sizes.to_vec());
        let mut cases = Vec::with_capacity(filter_sizes.len());
        let mut root = horizon.filter_root.clone();
        let mut count = horizon.filter_count;
        for &size in &filter_sizes {
            eprintln!("filter of {size} keys");
            let filter = inflate_filter(&base.store, root.clone(), count, size, &request_digest)?;
            root = filter.root.clone();
            count = filter.count;
            let when = Stamp::begin();
            let mut case = walk_case(&setup, &filter)?;
            case["when"] = Stamp::end(when).report();
            cases.push(case);
        }
        Some(cases)
    } else {
        None
    };

    let mut lines: Vec<Value> = Vec::new();
    for case in walk_report.iter().flatten() {
        lines.extend(lines_of(Some(case)));
    }
    lines.extend(lines_of(boundary_report.as_ref()));
    lines.extend(lines_of(duplicate_report.as_ref()));

    let report = json!({
        "benchmark": "resource-owed-profile",
        "preset": options.preset,
        "part": options.part,
        "machine": options.machine,
        "recorded_on": options.recorded_on,
        "started_utc": started_utc,
        "ended_utc": utc_now(),
        "walk_filter_sizes": options
            .filter_sizes
            .clone()
            .unwrap_or_else(|| preset.filter_sizes.to_vec()),
        "boundary_pass_sizes": pass_sizes,
        "boundary_samples": samples,
        "duplicate_check_rounds": duplicate_rounds,
        "source": {
            "git_commit": command_output("git", &["rev-parse", "HEAD"]),
            "git_dirty": !command_output("git", &["status", "--porcelain"]).is_empty(),
            "rustc": command_output("rustc", &["-vV"]),
        },
        "base_run": {
            "config": base.config.describe(),
            "days": base.day,
            "cut_revision": horizon.cut_revision(),
            "real_filter_keys": horizon.filter_count,
            "archive_head_archived_record_count": state.archive_head.archived_record_count,
        },
        "horizon_off_run": off_run,
        "cm_design_lines": {
            "warm_walk_total_ms_for_2048_lookups": WALK_LINE_MS,
            "horizon_added_ms_per_boundary": BOUNDARY_LINE_MS,
        },
        "measurement_1_walk": walk_report,
        "measurement_2_boundary": boundary_report,
        "measurement_2_duplicate_check": duplicate_report,
        "to_cm_design": lines,
        "elapsed_s": started.elapsed().as_secs_f64(),
    });
    let text = serde_json::to_string_pretty(&report)?;
    match options.output {
        Some(path) => fs::write(path, text)?,
        None => println!("{text}"),
    }
    Ok(())
}
