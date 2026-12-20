//! A host driver for the resource archive horizon (G-140) profiles,
//! `resource-archive-profile` (§11 test 26), `resource-filter-profile`
//! (§11 test 25) and `resource-owed-profile` (CM Design's two owed
//! measurements). Included by each binary with `#[path]`.
//!
//! The driver runs a real `Canwu` with the resource plugin, opted into the
//! horizon at activation (or, with [`HostConfig::horizon`] off, activated
//! without it: ordinary commits only, every archived record in the window),
//! and plays the host's part as CM would:
//!
//! - **Days and slots.** A simulated day has one or more slots. Each slot is
//!   an *archive boundary* (at most one archive commit, ordinary or horizon
//!   step) followed by an *operations boundary* (the retention
//!   acknowledgements of the slot's commit, then the day's workload). Horizon
//!   steps run only in a day's first archive boundary, so a run takes at most
//!   one step a day, the "one step a boundary" of §5 with daily boundaries.
//!   Because the acknowledgement settles in the operations boundary, every
//!   step finds the previous commit's retention finalized and acknowledged
//!   (no `HandleOpen`).
//! - **Months** are 30 days. An ordinary commit of every hot record applies
//!   on day 0 (and on day 15 with two ordinary commits a month); the month's
//!   advance opens on day 1, right after the month-end commit, so each cut
//!   removes whole months (§5, S37). Steps continue while an advance or a
//!   prune pass is open; an ordinary commit due the same day takes the
//!   boundary first, as "30 − ordinary commits" counts it.
//! - **Workload.** `Mix::All`: rejected allocation passes, one `Outcome`
//!   record each (every leaving record is a filter key). `Mix::Half`: tracked
//!   `SubmitDemand` commands whose demands expire a day later, one `Outcome`
//!   and one terminal `Demand` record each (about half the leaving records
//!   are filter keys). The share is measured, not assumed: each advance
//!   reports `K` (filter keys its close added) and `N` (records its cut
//!   removed).
//! - **Carries.** A small pin participant plugin pins a host-chosen key set
//!   (a process-wide static the driver sets before each opening step, never
//!   during an advance). At each opening the driver picks `C` keys whose
//!   current revision lies in `[cut in force, line)`, densely (consecutive in
//!   source order) or scattered (every `stride`-th), so a carry chunk reads
//!   one or many source blobs. Carried copies move to the step's revision,
//!   so a long carry builds up over advances (a key carried in month `m`
//!   leaves again about `H + 1` months later); the driver reports the carry
//!   each advance actually had beside its target.
//!
//! Everything is deterministic: ordered collections, fixed keys, fixed
//! seed. Only wall-clock times vary between runs.

use canwu_api::{
    ArchivePins, BoundaryRequest, Canwu, CanwuError, CommandEnvelope, CommandRequest,
    CommandRequestId, EntityRef, Issuer, KnowledgeHolderRef, PersonId, PluginRegistrar, Scenario,
    SimDuration, SimTime, SimulationPlugin, SimulationView,
};
use canwu_resource::{
    CompletionCapacityPartitionV1, DemandStatus, MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS,
    PartialFulfillmentPolicy, RESOURCE_ARCHIVE_BLOB_NAMESPACE,
    RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, RESOURCE_ARCHIVE_PIN_ARCHIVE, ResourceAccount,
    ResourceAccountId, ResourceAllocationRequestV1, ResourceArchiveHorizonLimitsV1,
    ResourceArchiveHorizonStateV1, ResourceArchiveIngressReceiptV1,
    ResourceArchiveRetentionHandleV1, ResourceArchiveRetentionPhaseV1, ResourceArchiveStepBudgetV1,
    ResourceArchiveStore, ResourceCommandV1, ResourceDefinitionId, ResourceDefinitionRevision,
    ResourceDefinitionRevisionId, ResourceDemand, ResourceDemandId, ResourceDemandSourcePolicyV1,
    ResourceError, ResourceLimitsV1, ResourceOperationKey, ResourceOperationRequestV1,
    ResourcePlugin, ResourceQualityId, ResourceRevision, ResourceScopeId, ResourceState,
    ResourceSubmitDemandRequestV1, ResourceTerminalRecordKeyV1, ResourceTieBreakKey,
    ResourceUnitRevision, ResourceUnitRevisionId, RunBudgetRevisionV1, enqueue_resource_allocation,
    enqueue_resource_archive, enqueue_resource_demand_expiry_wake, extend_resource_archive_filter,
    finalize_resource_archive_retention, resource_archive_horizon,
    resource_archive_lookup_key_digest, resource_archive_pin_key, resource_command, resource_state,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Instant;

pub type HostResult<T> = Result<T, Box<dyn Error>>;

pub const MINUTES_A_DAY: i64 = 1_440;
pub const DAYS_A_MONTH: i64 = 30;
/// The day of the month the month's advance opens: right after the
/// month-end ordinary commit of day 0.
pub const OPEN_DAY: i64 = 1;
/// The custodian who submits demands (`Mix::Half`).
const CUSTODIAN: u64 = 1;
/// The requester of the rejected allocation passes: an entity that owns no
/// demand, so every pass is one durable rejection.
const PASS_REQUESTER: u64 = 2;
const SEED: u64 = 0x00CA_4E55_0140;

/// §5's month formula, an upper estimate (review r8, N33):
/// `⌈C / 1,024⌉ + K / 570 + N / 3,000 + 1`.
#[must_use]
pub fn formula_steps(carried: u64, filter_keys: u64, leaving: u64) -> f64 {
    (carried as f64 / 1_024.0).ceil() + filter_keys as f64 / 570.0 + leaving as f64 / 3_000.0 + 1.0
}

pub fn milliseconds(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

// ---------------------------------------------------------------------------
// The store
// ---------------------------------------------------------------------------

type Objects = BTreeMap<(String, String), Vec<u8>>;

/// Store traffic since the store was made.
#[derive(Clone, Copy, Debug, Default)]
pub struct Traffic {
    pub loads: u64,
    pub loaded_bytes: u64,
    pub writes: u64,
    pub written_bytes: u64,
    pub blob_loads: u64,
    pub filter_loads: u64,
}

impl Traffic {
    #[must_use]
    pub fn since(self, earlier: Self) -> Self {
        Self {
            loads: self.loads - earlier.loads,
            loaded_bytes: self.loaded_bytes - earlier.loaded_bytes,
            writes: self.writes - earlier.writes,
            written_bytes: self.written_bytes - earlier.written_bytes,
            blob_loads: self.blob_loads - earlier.blob_loads,
            filter_loads: self.filter_loads - earlier.filter_loads,
        }
    }
}

#[derive(Default)]
struct Counters {
    loads: AtomicU64,
    loaded_bytes: AtomicU64,
    writes: AtomicU64,
    written_bytes: AtomicU64,
    blob_loads: AtomicU64,
    filter_loads: AtomicU64,
    /// While set, the ids of loaded source blobs are collected.
    track_blobs: AtomicBool,
    blobs: Mutex<BTreeSet<String>>,
    /// While set, the bytes written and read back by object kind
    /// (harness-only attribution of a step's enqueue).
    kinds: Mutex<Option<KindWindow>>,
    /// Whether a kind window is open: checked before taking `kinds`, so
    /// that loads outside a window (the prepare's) take no lock.
    kinds_open: AtomicBool,
}

/// The objects written since [`MemoryStore::begin_kinds`], and the bytes
/// written and read back by kind.
#[derive(Default)]
struct KindWindow {
    written_ids: BTreeSet<(String, String)>,
    bytes: KindBytes,
}

/// A step enqueue's store traffic by object kind (the namespace without its
/// `canwu.resource.archive.` prefix): the bytes it wrote, and the bytes it
/// loaded of objects it had written itself (the read-back).
#[derive(Clone, Debug, Default)]
pub struct KindBytes {
    pub written: BTreeMap<String, u64>,
    pub read_back: BTreeMap<String, u64>,
}

fn kind_of(namespace: &str) -> String {
    namespace
        .strip_prefix("canwu.resource.archive.")
        .unwrap_or(namespace)
        .to_owned()
}

/// An in-memory archive store, shared by the host and (as the run's
/// provider) by its boundaries. Every load and write is counted, from
/// either side; the host reads deltas around its own calls, when no
/// boundary runs.
#[derive(Clone, Default)]
pub struct MemoryStore {
    objects: Arc<RwLock<Objects>>,
    counters: Arc<Counters>,
}

impl MemoryStore {
    #[must_use]
    pub fn traffic(&self) -> Traffic {
        let counters = &self.counters;
        Traffic {
            loads: counters.loads.load(Ordering::Relaxed),
            loaded_bytes: counters.loaded_bytes.load(Ordering::Relaxed),
            writes: counters.writes.load(Ordering::Relaxed),
            written_bytes: counters.written_bytes.load(Ordering::Relaxed),
            blob_loads: counters.blob_loads.load(Ordering::Relaxed),
            filter_loads: counters.filter_loads.load(Ordering::Relaxed),
        }
    }

    /// Starts collecting the distinct source blobs loaded, from empty.
    pub fn track_blobs(&self) {
        self.counters
            .blobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.counters.track_blobs.store(true, Ordering::Relaxed);
    }

    /// Stops collecting and returns how many distinct source blobs were
    /// loaded since [`Self::track_blobs`].
    pub fn tracked_blobs(&self) -> u64 {
        self.counters.track_blobs.store(false, Ordering::Relaxed);
        self.counters
            .blobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len() as u64
    }

    /// Starts counting written and read-back bytes by object kind, from
    /// empty.
    pub fn begin_kinds(&self) {
        *self
            .counters
            .kinds
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(KindWindow::default());
        self.counters.kinds_open.store(true, Ordering::Relaxed);
    }

    /// Stops counting and returns the bytes by kind since
    /// [`Self::begin_kinds`].
    pub fn end_kinds(&self) -> KindBytes {
        self.counters.kinds_open.store(false, Ordering::Relaxed);
        self.counters
            .kinds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .map(|window| window.bytes)
            .unwrap_or_default()
    }

    /// Calls `visit` with every stored object, in (namespace, id) order.
    pub fn for_each_object(
        &self,
        mut visit: impl FnMut(&str, &str, &[u8]) -> HostResult<()>,
    ) -> HostResult<()> {
        let objects = self.objects.read().unwrap_or_else(PoisonError::into_inner);
        for ((namespace, id), bytes) in objects.iter() {
            visit(namespace, id, bytes)?;
        }
        Ok(())
    }

    /// Stored objects and bytes of one namespace.
    #[must_use]
    pub fn namespace_size(&self, namespace: &str) -> (u64, u64) {
        self.objects
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|((stored, _), _)| stored == namespace)
            .fold((0, 0), |(count, bytes), (_, value)| {
                (count + 1, bytes + value.len() as u64)
            })
    }

    fn load(&self, namespace: &str, object_id: &str) -> Option<Vec<u8>> {
        let counters = &self.counters;
        counters.loads.fetch_add(1, Ordering::Relaxed);
        if namespace == RESOURCE_ARCHIVE_BLOB_NAMESPACE {
            counters.blob_loads.fetch_add(1, Ordering::Relaxed);
            if counters.track_blobs.load(Ordering::Relaxed) {
                counters
                    .blobs
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(object_id.to_owned());
            }
        } else if namespace == RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE {
            counters.filter_loads.fetch_add(1, Ordering::Relaxed);
        }
        let value = self
            .objects
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned();
        if let Some(value) = &value {
            counters
                .loaded_bytes
                .fetch_add(value.len() as u64, Ordering::Relaxed);
            if counters.kinds_open.load(Ordering::Relaxed)
                && let Some(window) = counters
                    .kinds
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_mut()
                && window
                    .written_ids
                    .contains(&(namespace.to_owned(), object_id.to_owned()))
            {
                *window
                    .bytes
                    .read_back
                    .entry(kind_of(namespace))
                    .or_default() += value.len() as u64;
            }
        }
        value
    }

    /// Writes an object outside the counters: for objects a profile builds
    /// itself (the inflated filter).
    pub fn put_uncounted(&self, namespace: &str, object_id: &str, bytes: Vec<u8>) {
        self.objects
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((namespace.to_owned(), object_id.to_owned()), bytes);
    }
}

impl ResourceArchiveStore for MemoryStore {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), ResourceError> {
        self.counters.writes.fetch_add(1, Ordering::Relaxed);
        self.counters
            .written_bytes
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        if self.counters.kinds_open.load(Ordering::Relaxed)
            && let Some(window) = self
                .counters
                .kinds
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_mut()
        {
            window
                .written_ids
                .insert((namespace.to_owned(), object_id.to_owned()));
            *window.bytes.written.entry(kind_of(namespace)).or_default() += bytes.len() as u64;
        }
        self.objects
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((namespace.to_owned(), object_id.to_owned()), bytes.to_vec());
        Ok(())
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        Ok(self.load(namespace, object_id))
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

impl canwu_api::PluginArchiveObjectProvider for MemoryStore {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        Ok(self.load(namespace, object_id))
    }
}

// ---------------------------------------------------------------------------
// The pin participant
// ---------------------------------------------------------------------------

/// The resource archive pin keys the profile's participant pins. Set by the
/// driver before an opening step, never while an advance is open.
static PINS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
const PIN_HOLDER: &str = "profile:holder";

fn set_pins(keys: BTreeSet<String>) {
    *PINS.lock().unwrap_or_else(PoisonError::into_inner) = keys;
}

/// A participant of the resource archive's pin hook with no state of its
/// own: it pins the driver's key set for one holder. It stands for a holder
/// plugin whose live objects read archived records (production, force
/// supply); it skips the admission check such a plugin makes, which the
/// driver keeps by never changing the set while an advance is open.
pub struct PinPlugin;

impl SimulationPlugin for PinPlugin {
    fn name(&self) -> &'static str {
        "profile-pins"
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000140fe"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        registrar.register_archive_pin_participant(&[RESOURCE_ARCHIVE_PIN_ARCHIVE], pin_keys)
    }
}

fn pin_keys(_view: &SimulationView<'_>, pins: &mut ArchivePins<'_>) -> Result<(), CanwuError> {
    let keys = PINS.lock().unwrap_or_else(PoisonError::into_inner).clone();
    for key in &keys {
        pins.pin(key, PIN_HOLDER)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

/// What the workload leaves for the archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mix {
    /// Rejected allocation passes: every archived record is an `Outcome`.
    All,
    /// Demands submitted and expired: an `Outcome` and a `Demand` each.
    Half,
}

impl Mix {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all_outcomes",
            Self::Half => "half_outcomes",
        }
    }
}

/// When ordinary archive commits apply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ordinary {
    /// On day 0, and on day 15 too when 2.
    PerMonth(u32),
    /// In every archive boundary a step does not take, each archiving what
    /// one slot's operations left: small source blobs.
    EverySlot,
}

/// How the carry is chosen at each opening.
#[derive(Clone, Copy, Debug)]
pub struct Carry {
    /// Pinned keys an advance aims to carry (`C`).
    pub target: u64,
    /// 1 for dense (consecutive in source order), more for one key every
    /// `stride` records (scattered over source blobs).
    pub stride: u64,
}

impl Carry {
    pub const NONE: Self = Self {
        target: 0,
        stride: 1,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct HostConfig {
    pub mix: Mix,
    /// Archived records the workload leaves a month (`N`).
    pub records_per_month: u64,
    /// `H`, in days.
    pub min_age_days: i64,
    pub ordinary: Ordinary,
    /// Slots a day (archive boundary + operations boundary each).
    pub slots_per_day: i64,
    pub budget: ResourceArchiveStepBudgetV1,
    pub carry: Carry,
    /// Whether the driver opens an advance on [`OPEN_DAY`] of each month.
    pub advances: bool,
    /// Months in which no advance opens: `(first month, months)`.
    pub pause: Option<(i64, i64)>,
    /// Whether the root is activated with `ResourceLimitsV1::archive_horizon`
    /// (`min_age_days`). Off, the run has no horizon: set `advances` off too,
    /// and only ordinary commits apply.
    pub horizon: bool,
}

impl HostConfig {
    #[must_use]
    pub fn monthly(mix: Mix, records_per_month: u64, budget: ResourceArchiveStepBudgetV1) -> Self {
        Self {
            mix,
            records_per_month,
            min_age_days: 6 * DAYS_A_MONTH,
            ordinary: Ordinary::PerMonth(1),
            slots_per_day: 1,
            budget,
            carry: Carry::NONE,
            advances: true,
            pause: None,
            horizon: true,
        }
    }

    #[must_use]
    pub fn describe(&self) -> Value {
        json!({
            "horizon": self.horizon,
            "mix": self.mix.label(),
            "records_per_month": self.records_per_month,
            "min_age_days": self.min_age_days,
            "ordinary_commits": match self.ordinary {
                Ordinary::PerMonth(count) => json!(count),
                Ordinary::EverySlot => json!("every_slot"),
            },
            "slots_per_day": self.slots_per_day,
            "budget": {
                "max_records": self.budget.max_records,
                "max_read_bytes": self.budget.max_read_bytes,
                "max_write_bytes": self.budget.max_write_bytes,
            },
            "carry_target": self.carry.target,
            "carry_stride": self.carry.stride,
            "pause": self.pause,
        })
    }
}

// ---------------------------------------------------------------------------
// Records of what the driver measured
// ---------------------------------------------------------------------------

/// One horizon step: its host-side cost on the caller's thread and what it
/// held.
#[derive(Clone, Debug, Default)]
pub struct StepRecord {
    pub day: i64,
    pub opens: bool,
    pub closes: bool,
    pub prune_only: bool,
    pub selected: u64,
    pub carried: u64,
    pub filter_pages: u64,
    pub pruned: u64,
    /// `prepare_resource_archive_horizon` on the host's whole-root state.
    pub prepare_ms: f64,
    /// `enqueue_resource_archive`: the recompute, `store_and_verify` and
    /// the ingress, on the caller's thread.
    pub enqueue_ms: f64,
    pub enqueue_read_bytes: u64,
    pub enqueue_written_bytes: u64,
    pub enqueue_blob_loads: u64,
    /// The enqueue's written and read-back bytes by object kind
    /// (harness-only attribution).
    pub by_kind: KindBytes,
    /// The bytes the prepare charged the step as read and written: its own
    /// estimate (CM Design's D4), printed beside the measured
    /// `enqueue_read_bytes` and `enqueue_written_bytes` so an estimate that
    /// undercounts shows.
    pub estimated_read_bytes: u64,
    pub estimated_write_bytes: u64,
    /// The read-back the prepare charged against the read limit (G-140
    /// hardening H1), printed beside the measured read-back
    /// (`by_kind.read_back`).
    pub estimated_read_back_bytes: u64,
    /// Whether the prepare took a unit that did not fit what the budget had
    /// left (the progress rule: a forced carry chunk, build or prune unit,
    /// or an opening's line search over the budget). Its time counts
    /// against the 100 ms line like any step's (CM Design's D2 (5)).
    pub forced: bool,
    /// The bytes the prepare read to size the one unit it turned down, and
    /// the unit's kind (`None` when it turned none down): charged in
    /// `estimated_read_bytes`, the one excess the read rule allows.
    pub declined_read_bytes: u64,
    pub declined_unit: Option<String>,
    /// Whether the enqueue's own measured read or write passed a byte
    /// limit. Not a forced unit (see `forced`): the enqueue reads its
    /// check's re-reads and the read-back, which the rule bounds by the
    /// prepare's charge plus the declined unit; `read_split` splits a read
    /// past the limit.
    pub enqueue_over_limit: bool,
    /// For an enqueue read past the read limit: the part within the charge
    /// for the units taken, the part within the declined unit's sizing
    /// read, and any other part (CM Design, 2026-12-18: a nonzero `other`
    /// is a finding for CM Design).
    pub read_split: Option<ReadSplit>,
    pub applied: bool,
    pub refusal: Option<String>,
}

/// An enqueue read past the read limit, split: `charged` up to what the
/// prepare charged for the units it took (their reads and read-back),
/// `declined` up to the turned-down unit's sizing read, `other` the rest.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadSplit {
    pub charged: u64,
    pub declined: u64,
    pub other: u64,
}

impl ReadSplit {
    /// Splits `read` against a charge of `taken` and a declined read of
    /// `declined`.
    #[must_use]
    pub fn of(read: u64, taken: u64, declined: u64) -> Self {
        let charged = read.min(taken);
        let declined = (read - charged).min(declined);
        Self {
            charged,
            declined,
            other: read - charged - declined,
        }
    }
}

impl StepRecord {
    #[must_use]
    pub fn report(&self) -> Value {
        json!({
            "day": self.day,
            "opens": self.opens,
            "closes": self.closes,
            "prune_only": self.prune_only,
            "selected": self.selected,
            "carried": self.carried,
            "filter_pages": self.filter_pages,
            "pruned": self.pruned,
            "prepare_ms": self.prepare_ms,
            "enqueue_ms": self.enqueue_ms,
            "enqueue_read_bytes": self.enqueue_read_bytes,
            "enqueue_written_bytes": self.enqueue_written_bytes,
            "enqueue_blob_loads": self.enqueue_blob_loads,
            "written_by_kind": self.by_kind.written,
            "read_back_by_kind": self.by_kind.read_back,
            "estimated_read_bytes": self.estimated_read_bytes,
            "estimated_write_bytes": self.estimated_write_bytes,
            "estimated_read_back_bytes": self.estimated_read_back_bytes,
            "measured_read_back_bytes": self.by_kind.read_back.values().sum::<u64>(),
            "forced": self.forced,
            "declined_read_bytes": self.declined_read_bytes,
            "declined_unit": self.declined_unit,
            "enqueue_over_limit": self.enqueue_over_limit,
            "read_split": self.read_split.map(|split| json!({
                "charged": split.charged,
                "declined": split.declined,
                "other": split.other,
            })),
            "applied": self.applied,
            "refusal": self.refusal,
        })
    }
}

/// One advance with its prune pass.
#[derive(Clone, Debug, Default)]
pub struct AdvanceRecord {
    pub month: i64,
    pub opened_day: i64,
    pub closed_day: Option<i64>,
    pub pass_end_day: Option<i64>,
    pub cut_moved: bool,
    /// The next advance opened before this one's prune pass ended: the pass
    /// was replaced at the next close, and this advance did not fit its
    /// month. Its `prune_steps` count only the steps before that opening.
    pub superseded: bool,
    pub carry_target: u64,
    pub pinned: u64,
    /// Steps from the opening to the close, both included.
    pub advance_steps: u64,
    /// Prune-only steps after the close until the pass ended.
    pub prune_steps: u64,
    pub refused_steps: u64,
    /// Ordinary commits applied between the opening and the pass's end.
    pub ordinary_commits: u64,
    /// `C`: carried records.
    pub carried: u64,
    /// `K`: filter keys the close added.
    pub filter_keys: u64,
    /// `N`: records the cut removed from the window.
    pub leaving: u64,
    pub filter_count_before: u64,
    pub cut_before: u64,
    pub behind_before: u64,
    pub pruned: u64,
    pub prune_written_bytes: u64,
    pub blob_loads: u64,
    pub distinct_blobs: u64,
    pub steps: Vec<StepRecord>,
}

impl AdvanceRecord {
    /// Horizon steps of the advance with its prune pass: CM's STOP counts
    /// these (review r8, N33; CM Design 2026-12-11).
    #[must_use]
    pub fn horizon_steps(&self) -> u64 {
        self.advance_steps + self.prune_steps
    }

    #[must_use]
    pub fn formula(&self) -> f64 {
        formula_steps(self.carried, self.filter_keys, self.leaving)
    }

    #[must_use]
    pub fn finished(&self) -> bool {
        self.closed_day.is_some()
            && (!self.cut_moved || self.pass_end_day.is_some() || self.superseded)
    }

    /// Whether the advance with its prune pass ended within the month it
    /// opened in (before the month-end save).
    #[must_use]
    pub fn fits_month(&self) -> bool {
        !self.superseded
            && self.closed_day.is_some()
            && self
                .pass_end_day
                .or(self.closed_day)
                .is_some_and(|day| day < (self.month + 1) * DAYS_A_MONTH)
    }

    /// The applied steps by what they did, first match: the opening, a
    /// prune-only step, a carry chunk, a filter build that wrote pages, the
    /// close, and `other` (a step that carried, built and pruned nothing).
    #[must_use]
    pub fn steps_by_kind(&self) -> Value {
        let mut kinds = BTreeMap::new();
        for step in self.steps.iter().filter(|step| step.applied) {
            let kind = if step.opens {
                "open"
            } else if step.prune_only {
                "prune"
            } else if step.carried > 0 {
                "carry"
            } else if step.filter_pages > 0 {
                "filter"
            } else if step.closes {
                "close"
            } else {
                "other"
            };
            *kinds.entry(kind).or_insert(0_u64) += 1;
        }
        json!(kinds)
    }

    /// The advance's horizon time on the caller's thread: its applied steps'
    /// prepares and enqueues, summed.
    #[must_use]
    pub fn horizon_ms(&self) -> (f64, f64) {
        self.steps
            .iter()
            .filter(|step| step.applied)
            .fold((0.0, 0.0), |(prepare, enqueue), step| {
                (prepare + step.prepare_ms, enqueue + step.enqueue_ms)
            })
    }

    fn slowest(&self, forced: Option<bool>) -> Option<&StepRecord> {
        self.steps
            .iter()
            .filter(|step| step.applied && forced.is_none_or(|forced| step.forced == forced))
            .max_by(|left, right| left.enqueue_ms.total_cmp(&right.enqueue_ms))
    }

    #[must_use]
    pub fn report(&self, steps: bool) -> Value {
        let closing = self.steps.iter().find(|step| step.closes && step.applied);
        let slowest = self.slowest(None);
        let slowest_forced = self.slowest(Some(true));
        let slowest_unforced = self.slowest(Some(false));
        let outcome_share = if self.leaving == 0 {
            None
        } else {
            Some(self.filter_keys as f64 / self.leaving as f64)
        };
        let measured = self.horizon_steps();
        let formula = self.formula();
        let (prepare_ms, enqueue_ms) = self.horizon_ms();
        json!({
            "month": self.month,
            "opened_day": self.opened_day,
            "closed_day": self.closed_day,
            "prune_pass_end_day": self.pass_end_day,
            "prune_done_before_month_end": self
                .pass_end_day
                .map(|day| day < (self.month + 1) * DAYS_A_MONTH),
            "fits_its_month": self.fits_month(),
            "superseded_by_next_opening": self.superseded,
            "cut_moved": self.cut_moved,
            "carry_target": self.carry_target,
            "pinned": self.pinned,
            "carried_C": self.carried,
            "filter_keys_K": self.filter_keys,
            "leaving_records_N": self.leaving,
            "measured_outcome_share": outcome_share,
            "advance_steps": self.advance_steps,
            "prune_steps": self.prune_steps,
            "refused_steps": self.refused_steps,
            "ordinary_commits_meanwhile": self.ordinary_commits,
            "horizon_steps_measured": measured,
            "horizon_steps_formula": formula,
            "measured_minus_formula": measured as f64 - formula,
            "boundaries_with_ordinary_commits": measured + self.ordinary_commits,
            "steps_by_kind": self.steps_by_kind(),
            "horizon_prepare_ms": prepare_ms,
            "horizon_enqueue_ms": enqueue_ms,
            "pruned_entries": self.pruned,
            "prune_written_bytes_per_entry": if self.pruned == 0 {
                None
            } else {
                Some(self.prune_written_bytes as f64 / self.pruned as f64)
            },
            "source_blob_loads": self.blob_loads,
            "distinct_source_blobs": self.distinct_blobs,
            "slowest_step_ms": slowest.map(|step| step.enqueue_ms),
            "slowest_forced_step_ms": slowest_forced.map(|step| step.enqueue_ms),
            "slowest_unforced_step_ms": slowest_unforced.map(|step| step.enqueue_ms),
            "forced_steps": self.steps.iter().filter(|step| step.applied && step.forced).count(),
            "closing_step_ms": closing.map(|step| step.enqueue_ms),
            "steps": if steps {
                Value::Array(self.steps.iter().map(StepRecord::report).collect())
            } else {
                Value::Null
            },
        })
    }
}

// ---------------------------------------------------------------------------
// The driver
// ---------------------------------------------------------------------------

fn custodian() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(CUSTODIAN))
}

/// The requester of rejected allocation passes: a run entity that owns no
/// demand.
#[must_use]
pub fn pass_requester() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(PASS_REQUESTER))
}

fn entities() -> Vec<EntityRef> {
    vec![
        EntityRef::Person(PersonId::new(CUSTODIAN)),
        EntityRef::Person(PersonId::new(PASS_REQUESTER)),
    ]
}

fn unit() -> Result<ResourceUnitRevisionId, ResourceError> {
    ResourceUnitRevisionId::new("profile:unit:measure:v1")
}

fn resource() -> Result<ResourceDefinitionRevisionId, ResourceError> {
    ResourceDefinitionRevisionId::new("profile:resource:stock:v1")
}

fn account(name: &str) -> Result<ResourceAccountId, ResourceError> {
    ResourceAccountId::new(format!("profile:account:{name}"))
}

/// A root opted into the horizon at activation, with the definitions,
/// accounts and run budget the demand workload needs (as in
/// `gap_g122_resource_demand_expiry_at_instant.rs`), and the hot budgets
/// raised to their hard maxima so that a month of records fits.
pub fn opening_state(config: &HostConfig) -> HostResult<ResourceState> {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES;
    limits.max_archive_maintenance_receipts = ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES;
    limits.max_operation_outcomes = ResourceLimitsV1::MAX_OPERATION_OUTCOMES;
    limits.max_state_bytes = ResourceLimitsV1::MAX_AUTHORITATIVE_STATE_BYTES;
    let active = ResourceLimitsV1::HARD_ACTIVE_PER_SHARD * ResourceLimitsV1::MAX_SHARDS;
    limits.max_demands = active;
    limits.max_due_entries = active;
    limits.max_dirty_demands = ResourceLimitsV1::MAX_ALLOCATION_CANDIDATES;
    limits.archive_horizon = config.horizon.then(|| ResourceArchiveHorizonLimitsV1 {
        min_age: SimDuration::minutes(config.min_age_days * MINUTES_A_DAY),
    });
    limits.validate()?;
    let mut state = ResourceState::empty(limits)?;
    state.install_run_budget(
        RunBudgetRevisionV1 {
            revision: ResourceRevision::INITIAL,
            total_completion_units: 1_000_000,
            shared_pending_slots: 4,
            partitions: vec![CompletionCapacityPartitionV1 {
                authority: custodian(),
                operation_namespace: "profile.resource".to_owned(),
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
        resource: ResourceDefinitionId::new("profile:resource:stock")?,
        revision: ResourceRevision::INITIAL,
        canonical_unit: unit()?,
        quality: ResourceQualityId::new("profile:quality:standard")?,
        scope: ResourceScopeId::new("profile:scope:market")?,
        effective_from: SimTime::EPOCH,
        effective_until: None,
        process_suitability: BTreeSet::new(),
        semantic_digest: "1".repeat(64),
    })?;
    for (name, balance) in [("left", 40), ("right", 60)] {
        state.install_opening_account(ResourceAccount {
            id: account(name)?,
            revision: ResourceRevision::INITIAL,
            custodian: custodian(),
            resource_revision: resource()?,
            unit_revision: unit()?,
            balance,
            capacity: None,
            protected_floor_policy: None,
            closed: false,
            place_scope: None,
        })?;
    }
    Ok(state)
}

/// A demand of 1 of the custodian that expires at `expires_at`.
fn demand(index: u64, expires_at: SimTime) -> Result<ResourceDemand, ResourceError> {
    Ok(ResourceDemand {
        id: ResourceDemandId::new(format!("profile:demand:{index}"))?,
        revision: ResourceRevision::INITIAL,
        requester: custodian(),
        source_policy: ResourceDemandSourcePolicyV1::ExactAccounts(vec![
            account("left")?,
            account("right")?,
        ]),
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
        tie_break: ResourceTieBreakKey::new(format!("profile:tie:{index}"))?,
        admitted_sequence: 0,
        protected_floor_policy: None,
        protection_override_class: None,
        status: DemandStatus::Open,
        rejection_reason: None,
    })
}

/// Builds a run from a resource root at `at`, with the store attached.
pub fn run_from_state(state: ResourceState, at: SimTime, store: &MemoryStore) -> HostResult<Canwu> {
    run_from_state_with(state, at, Arc::new(store.clone()))
}

/// [`run_from_state`] with any provider attached (a file store).
pub fn run_from_state_with(
    state: ResourceState,
    at: SimTime,
    provider: Arc<dyn canwu_api::PluginArchiveObjectProvider + Send + Sync>,
) -> HostResult<Canwu> {
    run_from_state_with_people(state, at, provider, 0)
}

/// The first person id of the requesters [`with_accepted_demands`] gives a
/// demand each.
pub const ACCEPTED_REQUESTER_BASE: u64 = 1_000;
/// The balance of the stock account [`with_accepted_demands`] opens.
pub const ACCEPTED_STOCK: u64 = 1_000_000;

/// The requester of accepted allocation pass `index`: a run entity (with
/// [`run_from_state_with_people`]) that owns one demand of 1 that the stock
/// covers (with [`with_accepted_demands`]).
#[must_use]
pub fn accepted_requester(index: usize) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(ACCEPTED_REQUESTER_BASE + index as u64))
}

/// [`run_from_state_with`] with `people` more persons in the run, the
/// requesters [`accepted_requester`] names.
pub fn run_from_state_with_people(
    state: ResourceState,
    at: SimTime,
    provider: Arc<dyn canwu_api::PluginArchiveObjectProvider + Send + Sync>,
    people: usize,
) -> HostResult<Canwu> {
    let resource = ResourcePlugin::default();
    let pins = PinPlugin;
    let mut entities = entities();
    entities.extend(
        (0..people)
            .map(|index| EntityRef::Person(PersonId::new(ACCEPTED_REQUESTER_BASE + index as u64))),
    );
    let scenario = Scenario::new(at, entities).with_domain_records(state.into_records()?);
    let plugins: [&dyn SimulationPlugin; 2] = [&resource, &pins];
    let mut run = Canwu::new_with_plugins(SEED, scenario, &plugins)?;
    run.set_plugin_archive_object_provider(provider);
    Ok(run)
}

/// The root with what accepted allocation passes need: a stock account of
/// the custodian holding [`ACCEPTED_STOCK`], and `count` open `Pooled`
/// demands of 1, due already and expiring ten years after `at`, one for each
/// requester [`accepted_requester`]`(0..count)`. A pass of requester `i` then
/// has exactly one candidate (its own demand), which the stock covers, so it
/// is applied, provided it names the state revision it settles at.
pub fn with_accepted_demands(
    mut state: ResourceState,
    count: usize,
    at: SimTime,
) -> HostResult<ResourceState> {
    state.install_opening_account(ResourceAccount {
        id: account("stock")?,
        revision: ResourceRevision::INITIAL,
        custodian: custodian(),
        resource_revision: resource()?,
        unit_revision: unit()?,
        balance: ACCEPTED_STOCK,
        capacity: None,
        protected_floor_policy: None,
        closed: false,
        place_scope: None,
    })?;
    let expires_at = at + SimDuration::minutes(10 * 365 * MINUTES_A_DAY);
    for index in 0..count {
        state.install_demand(ResourceDemand {
            id: ResourceDemandId::new(format!("profile:accepted:{index}"))?,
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
            tie_break: ResourceTieBreakKey::new(format!("profile:accepted-tie:{index}"))?,
            admitted_sequence: 0,
            protected_floor_policy: None,
            protection_override_class: None,
            status: DemandStatus::Open,
            rejection_reason: None,
        })?;
    }
    Ok(state)
}

/// The time of slot `slot`'s archive boundary on `day`; its operations
/// boundary is half a slot later.
fn slot_time(day: i64, slot: i64, slots: i64) -> (SimTime, SimTime) {
    let length = MINUTES_A_DAY / slots;
    let start = day * MINUTES_A_DAY + slot * length;
    (
        SimTime::EPOCH + SimDuration::minutes(start),
        SimTime::EPOCH + SimDuration::minutes(start + length / 2),
    )
}

pub struct Host {
    pub run: Canwu,
    pub store: MemoryStore,
    pub config: HostConfig,
    pub day: i64,
    next_command: u64,
    next_operation: u64,
    /// Operations the workload has sent so far (pacing).
    operations_due: u64,
    acks: Vec<ResourceArchiveIngressReceiptV1>,
    /// Pin key of every tracked archived record → its current index
    /// revision and source order.
    positions: BTreeMap<String, (u64, u64)>,
    /// The same, by (revision, order).
    by_position: BTreeMap<(u64, u64), String>,
    next_order: u64,
    last_open_month: Option<i64>,
    pub advances: Vec<AdvanceRecord>,
    /// Ordinary commits applied, by month.
    pub ordinary_by_month: BTreeMap<i64, u64>,
    /// Horizon steps applied, by month.
    pub steps_by_month: BTreeMap<i64, u64>,
    pub refusals: u64,
}

impl Host {
    pub fn new(config: HostConfig) -> HostResult<Self> {
        let store = MemoryStore::default();
        let run = run_from_state(opening_state(&config)?, SimTime::EPOCH, &store)?;
        set_pins(BTreeSet::new());
        Ok(Self {
            run,
            store,
            config,
            day: 0,
            next_command: 1,
            next_operation: 0,
            operations_due: 0,
            acks: Vec::new(),
            positions: BTreeMap::new(),
            by_position: BTreeMap::new(),
            next_order: 0,
            last_open_month: None,
            advances: Vec::new(),
            ordinary_by_month: BTreeMap::new(),
            steps_by_month: BTreeMap::new(),
            refusals: 0,
        })
    }

    #[must_use]
    pub fn month(&self) -> i64 {
        self.day / DAYS_A_MONTH
    }

    /// A host with this host's bookkeeping driving `run`, a fork or a
    /// restore of this host's run at the same time, on the same store.
    #[must_use]
    pub fn with_run(&self, run: Canwu) -> Self {
        Self {
            run,
            store: self.store.clone(),
            config: self.config,
            day: self.day,
            next_command: self.next_command,
            next_operation: self.next_operation,
            operations_due: self.operations_due,
            acks: self.acks.clone(),
            positions: self.positions.clone(),
            by_position: self.by_position.clone(),
            next_order: self.next_order,
            last_open_month: self.last_open_month,
            advances: self.advances.clone(),
            ordinary_by_month: self.ordinary_by_month.clone(),
            steps_by_month: self.steps_by_month.clone(),
            refusals: self.refusals,
        }
    }

    fn closes(&self) -> usize {
        self.advances
            .iter()
            .filter(|advance| advance.closed_day.is_some())
            .count()
    }

    /// Runs slot by slot until an advance closes, and returns right after
    /// the archive boundary of the close, before that slot's operations
    /// boundary: the next boundary the run settles is the first after the
    /// close. The host is then mid-slot; use its run (fork it) and drop the
    /// host. Returns whether a close happened within `max_days`.
    pub fn run_until_close(&mut self, max_days: i64) -> HostResult<bool> {
        let slots = self.config.slots_per_day;
        for _ in 0..max_days {
            for slot in 0..slots {
                let (archive_at, operations_at) = slot_time(self.day, slot, slots);
                let closes = self.closes();
                self.archive_boundary(slot, archive_at)?;
                if self.closes() > closes {
                    return Ok(true);
                }
                self.operations_boundary(slot, operations_at)?;
            }
            self.day += 1;
        }
        Ok(false)
    }

    pub fn horizon(&self) -> HostResult<Option<ResourceArchiveHorizonStateV1>> {
        Ok(resource_archive_horizon(&self.run)?)
    }

    pub fn state(&self) -> HostResult<ResourceState> {
        Ok(resource_state(&self.run)?
            .ok_or("the resource root is missing")?
            .1)
    }

    /// Replaces the run with one restored from `state` at the run's time,
    /// on the same store: a fresh attachment, so a cold filter cache. The
    /// host's duty after a load (the expiry wake) is done again.
    pub fn restore(&mut self, state: ResourceState) -> HostResult<()> {
        if !self.acks.is_empty() {
            return Err("a restore with acknowledgements still due".into());
        }
        self.run = run_from_state(state, self.run.time(), &self.store)?;
        if self.config.mix == Mix::Half {
            enqueue_resource_demand_expiry_wake(&mut self.run)?;
        }
        Ok(())
    }

    /// Runs whole days until `months` months have passed.
    pub fn run_months(&mut self, months: i64) -> HostResult<()> {
        let end = (self.month() + months) * DAYS_A_MONTH;
        while self.day < end {
            self.run_day()?;
        }
        Ok(())
    }

    /// Runs whole months until `done` holds after a month or `limit`
    /// months have passed. Returns whether `done` held.
    pub fn run_until(&mut self, limit: i64, done: impl Fn(&Self) -> bool) -> HostResult<bool> {
        let end = self.month() + limit;
        while self.month() < end {
            self.run_months(1)?;
            if done(self) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn run_day(&mut self) -> HostResult<()> {
        let slots = self.config.slots_per_day;
        for slot in 0..slots {
            let (archive_at, operations_at) = slot_time(self.day, slot, slots);
            self.archive_boundary(slot, archive_at)?;
            self.operations_boundary(slot, operations_at)?;
        }
        self.day += 1;
        Ok(())
    }

    fn ordinary_due(&self, slot: i64) -> bool {
        let day = self.day % DAYS_A_MONTH;
        match self.config.ordinary {
            Ordinary::PerMonth(count) => slot == 0 && (day == 0 || (count >= 2 && day == 15)),
            Ordinary::EverySlot => true,
        }
    }

    fn paused(&self) -> bool {
        self.config
            .pause
            .is_some_and(|(first, months)| (first..first + months).contains(&self.month()))
    }

    /// At most one archive commit: a month's ordinary commit takes the
    /// boundary before a step; with `EverySlot`, a step takes the day's first
    /// boundary and ordinary commits the others.
    ///
    /// `enqueue_resource_archive` queues the commit at the run's time, and a
    /// boundary cannot step past queued ingress, so the run first steps to
    /// `at` with a boundary of its own.
    fn archive_boundary(&mut self, slot: i64, at: SimTime) -> HostResult<()> {
        if self.run.time() < at {
            self.settle_due(at)?;
            self.run.settle_boundary(BoundaryRequest::at(at))?;
        }
        let step = slot == 0 && self.step_due()?;
        match self.config.ordinary {
            Ordinary::PerMonth(_) => {
                if self.ordinary_due(slot) && self.ordinary_commit(at)? {
                    return Ok(());
                }
                if step {
                    self.horizon_step(at)?;
                }
            }
            Ordinary::EverySlot => {
                if !(step && self.horizon_step(at)?) {
                    self.ordinary_commit(at)?;
                }
            }
        }
        Ok(())
    }

    /// Whether a horizon step is due today: an advance or a prune pass is
    /// open, or it is the month's opening day.
    fn step_due(&self) -> HostResult<bool> {
        let horizon = self.horizon()?;
        let busy = horizon
            .as_ref()
            .is_some_and(|horizon| horizon.advance.is_some() || horizon.prune.is_some());
        Ok(busy || self.opening_today())
    }

    fn opening_today(&self) -> bool {
        self.config.advances
            && self.day % DAYS_A_MONTH >= OPEN_DAY
            && self.last_open_month != Some(self.month())
            && !self.paused()
    }

    /// One ordinary commit of every hot candidate. Returns whether one was
    /// enqueued.
    fn ordinary_commit(&mut self, at: SimTime) -> HostResult<bool> {
        let state = self.state()?;
        let candidates = state
            .terminal_archive_candidates
            .len()
            .min(MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS)
            .min(state.limits.max_archive_candidates);
        if candidates == 0 {
            return Ok(false);
        }
        let prepared = state.prepare_resource_archive(candidates, &self.store)?;
        drop(state);
        let receipt = enqueue_resource_archive(&mut self.run, &prepared, &self.store)?;
        self.run.settle_boundary(BoundaryRequest::at(at))?;
        let (applied, _) = self.disposition(&receipt)?;
        if applied {
            let revision = self.state()?.archive_head.revision;
            self.track(&prepared.selected, revision)?;
            *self.ordinary_by_month.entry(self.month()).or_default() += 1;
            if let Some(advance) = self.advances.last_mut()
                && !advance.finished()
            {
                advance.ordinary_commits += 1;
            }
        }
        self.acks.push(receipt);
        Ok(true)
    }

    /// Whether the commit of `receipt` applied, and its horizon refusal.
    fn disposition(
        &self,
        receipt: &ResourceArchiveIngressReceiptV1,
    ) -> HostResult<(bool, Option<String>)> {
        let state = self.state()?;
        let refusal = state
            .archive_maintenance_receipts
            .values()
            .find(|terminal| terminal.retention_handle_id == receipt.retention_handle_id)
            .and_then(|terminal| terminal.horizon_refusal.as_ref())
            .map(|refusal| format!("{refusal:?}"));
        let applied = state
            .archive_retention_handles
            .get(&receipt.retention_handle_id)
            .is_some_and(|handle| {
                matches!(handle.phase, ResourceArchiveRetentionPhaseV1::Committed)
            });
        Ok((applied, refusal))
    }

    /// Records that `keys` now sit at `revision` in the index. Only
    /// `Outcome` and `Demand` keys are tracked: those are what the driver
    /// pins.
    fn track(&mut self, keys: &[ResourceTerminalRecordKeyV1], revision: u64) -> HostResult<()> {
        for key in keys {
            if !matches!(
                key,
                ResourceTerminalRecordKeyV1::Outcome(_) | ResourceTerminalRecordKeyV1::Demand(_)
            ) {
                continue;
            }
            let pin = resource_archive_pin_key(key)?;
            if let Some(old) = self.positions.remove(&pin) {
                self.by_position.remove(&old);
            }
            let position = (revision, self.next_order);
            self.next_order += 1;
            self.positions.insert(pin.clone(), position);
            self.by_position.insert(position, pin);
        }
        Ok(())
    }

    /// Chooses the pins of the advance about to open: `C` tracked keys in
    /// `[cut in force, line)`, dense or every `stride`-th, in source order.
    fn choose_pins(&mut self, horizon: Option<&ResourceArchiveHorizonStateV1>) -> u64 {
        let mut chosen = BTreeSet::new();
        if let Some(horizon) = horizon
            && self.config.carry.target > 0
            && horizon.line.is_some()
            && horizon.line_revision() > horizon.cut_revision()
        {
            let range = (horizon.cut_revision(), 0)..(horizon.line_revision(), 0);
            let stride = self.config.carry.stride.max(1);
            for (index, (_, pin)) in self.by_position.range(range).enumerate() {
                if chosen.len() as u64 >= self.config.carry.target {
                    break;
                }
                if index as u64 % stride == 0 {
                    chosen.insert(pin.clone());
                }
            }
        }
        // Keys behind the cut in force have left for good unless pinned:
        // forget them.
        if let Some(horizon) = horizon {
            let stale: Vec<_> = self
                .by_position
                .range(..(horizon.cut_revision(), 0))
                .map(|(position, pin)| (*position, pin.clone()))
                .collect();
            for (position, pin) in stale {
                self.by_position.remove(&position);
                self.positions.remove(&pin);
            }
        }
        let pinned = chosen.len() as u64;
        set_pins(chosen);
        pinned
    }

    /// Prepares, enqueues and settles one horizon step, recording its cost.
    /// Returns whether a step was due (the prepare gave one).
    fn horizon_step(&mut self, at: SimTime) -> HostResult<bool> {
        let before = self.horizon()?;
        let advance_open = before
            .as_ref()
            .is_some_and(|horizon| horizon.advance.is_some());
        let open = !advance_open && self.opening_today();
        let pinned = if open {
            Some(self.choose_pins(before.as_ref()))
        } else {
            None
        };
        let state = self.state()?;
        let pins = self.run.archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)?;
        let traffic = self.store.traffic();
        let started = Instant::now();
        // The diagnostic form, for the prepare's own estimate of the step
        // (CM Design's D4); the same step as `prepare_resource_archive_horizon`.
        let prepared = state.prepare_resource_archive_horizon_estimated(
            1,
            self.config.budget,
            open,
            &self.store,
            at,
            None,
            &pins,
        )?;
        let prepare_ms = milliseconds(started);
        let prepare_traffic = self.store.traffic().since(traffic);
        drop(state);
        if open {
            // Opened or not, the month's chance to open is spent.
            self.last_open_month = Some(self.month());
        }
        let Some((prepared, estimate)) = prepared else {
            return Ok(false);
        };
        let step = prepared
            .horizon
            .clone()
            .ok_or("a horizon step without its extension")?;
        if step.open.is_some() {
            if let Some(previous) = self.advances.last_mut()
                && previous.closed_day.is_some()
                && previous.cut_moved
                && previous.pass_end_day.is_none()
            {
                previous.superseded = true;
            }
            self.store.track_blobs();
            self.advances.push(AdvanceRecord {
                month: self.month(),
                opened_day: self.day,
                carry_target: self.config.carry.target,
                pinned: pinned.unwrap_or_default(),
                filter_count_before: before.as_ref().map_or(0, |horizon| horizon.filter_count),
                cut_before: before
                    .as_ref()
                    .map_or(1, ResourceArchiveHorizonStateV1::cut_revision),
                behind_before: before
                    .as_ref()
                    .and_then(|horizon| horizon.cut.as_ref())
                    .map_or(0, |cut| cut.behind_record_count),
                ..AdvanceRecord::default()
            });
        }
        let traffic = self.store.traffic();
        self.store.begin_kinds();
        let started = Instant::now();
        let receipt = enqueue_resource_archive(&mut self.run, &prepared, &self.store);
        let enqueue_ms = milliseconds(started);
        let by_kind = self.store.end_kinds();
        let receipt = receipt?;
        let enqueue_traffic = self.store.traffic().since(traffic);
        self.run.settle_boundary(BoundaryRequest::at(at))?;
        let (applied, refusal) = self.disposition(&receipt)?;
        self.acks.push(receipt);
        let read_over = self
            .config
            .budget
            .max_read_bytes
            .is_some_and(|limit| enqueue_traffic.loaded_bytes > limit);
        let enqueue_over_limit = read_over
            || self
                .config
                .budget
                .max_write_bytes
                .is_some_and(|limit| enqueue_traffic.written_bytes > limit);
        let read_split = read_over.then(|| {
            ReadSplit::of(
                enqueue_traffic.loaded_bytes,
                (estimate.read_bytes - estimate.declined_read_bytes) + estimate.read_back_bytes,
                estimate.declined_read_bytes,
            )
        });
        let record = StepRecord {
            day: self.day,
            opens: step.open.is_some(),
            closes: step.closes,
            prune_only: step.open.is_none()
                && step.build.is_none()
                && prepared.carried.is_empty()
                && !advance_open,
            selected: prepared.selected.len() as u64,
            carried: prepared.carried.len() as u64,
            filter_pages: prepared.filter_pages.len() as u64,
            pruned: step.pruned.len() as u64,
            prepare_ms,
            enqueue_ms,
            enqueue_read_bytes: enqueue_traffic.loaded_bytes,
            enqueue_written_bytes: enqueue_traffic.written_bytes,
            enqueue_blob_loads: enqueue_traffic.blob_loads + prepare_traffic.blob_loads,
            by_kind,
            estimated_read_bytes: estimate.read_bytes,
            estimated_write_bytes: estimate.write_bytes,
            estimated_read_back_bytes: estimate.read_back_bytes,
            forced: estimate.forced,
            declined_read_bytes: estimate.declined_read_bytes,
            declined_unit: estimate.declined_unit.map(|unit| format!("{unit:?}")),
            enqueue_over_limit,
            read_split,
            applied,
            refusal,
        };
        if applied {
            *self.steps_by_month.entry(self.month()).or_default() += 1;
            let revision = self.state()?.archive_head.revision;
            self.track(&prepared.carried, revision)?;
        } else {
            self.refusals += 1;
        }
        let after = self.horizon()?;
        if let Some(advance) = self.advances.last_mut()
            && !advance.finished()
        {
            advance.blob_loads += record.enqueue_blob_loads;
            if !applied {
                advance.refused_steps += 1;
            } else if advance.closed_day.is_none() {
                advance.advance_steps += 1;
                advance.carried += record.carried;
            } else {
                advance.prune_steps += 1;
            }
            if applied {
                advance.pruned += record.pruned;
                if record.pruned > 0 {
                    advance.prune_written_bytes += record.enqueue_written_bytes;
                }
            }
            if applied && step.closes {
                advance.closed_day = Some(self.day);
                let after = after.as_ref().ok_or("the horizon state vanished")?;
                advance.filter_keys = after.filter_count - advance.filter_count_before;
                let behind = after.cut.as_ref().map_or(0, |cut| cut.behind_record_count);
                advance.leaving = behind - advance.behind_before;
                advance.cut_moved = after.cut_revision() > advance.cut_before;
                advance.distinct_blobs = self.store.tracked_blobs();
            }
            if applied
                && advance.closed_day.is_some()
                && after
                    .as_ref()
                    .is_some_and(|horizon| horizon.prune.is_none())
                && advance.pass_end_day.is_none()
                && advance.cut_moved
            {
                advance.pass_end_day = Some(self.day);
            }
            advance.steps.push(record);
        }
        Ok(true)
    }

    fn operations_boundary(&mut self, slot: i64, at: SimTime) -> HostResult<()> {
        for receipt in std::mem::take(&mut self.acks) {
            finalize_resource_archive_retention(&mut self.run, &self.store, &receipt)?;
        }
        let slots = self.config.slots_per_day;
        // Operations a month: one record each for passes, two for demands.
        let per_month = match self.config.mix {
            Mix::All => self.config.records_per_month,
            Mix::Half => self.config.records_per_month / 2,
        };
        let global = (self.day * slots + slot + 1) as u64;
        let target = per_month * global / (DAYS_A_MONTH * slots) as u64;
        let operations = target.saturating_sub(self.operations_due);
        self.operations_due = target;
        match self.config.mix {
            Mix::All => self.passes(operations, at)?,
            Mix::Half => {
                // A command is admitted only at the revision it names, and
                // every settled boundary moves the revision: settle what is
                // due first, so that the demands can name consecutive
                // revisions from the current one.
                self.settle_due(at)?;
                self.demands(operations, at)?;
            }
        }
        self.settle_due(at)
    }

    fn passes(&mut self, count: u64, at: SimTime) -> HostResult<()> {
        if count == 0 {
            return Ok(());
        }
        let revision = self.state()?.state_revision;
        for _ in 0..count {
            let key = ResourceOperationKey::new(format!("profile:pass:{}", self.next_operation))?;
            self.next_operation += 1;
            enqueue_resource_allocation(
                &mut self.run,
                at,
                &pass_requester(),
                &ResourceAllocationRequestV1 {
                    operation_key: key,
                    expected_state_revision: revision,
                    at,
                    candidate_limit: 1,
                },
            )?;
        }
        Ok(())
    }

    /// Queues `count` tracked `SubmitDemand` commands at `at`. One boundary
    /// admits them all: each names the revision the commands before it
    /// leave (each admitted command advances the revision by one), the way
    /// G-121 queues decisions due at one instant. With one revision for all,
    /// only the first was admitted and the rest were refused as stale.
    fn demands(&mut self, count: u64, at: SimTime) -> HostResult<()> {
        let expires_at = at + SimDuration::minutes(MINUTES_A_DAY);
        let revision = self.run.revision();
        for offset in 0..count {
            let index = self.next_operation;
            self.next_operation += 1;
            let request = ResourceOperationRequestV1::SubmitDemand(ResourceSubmitDemandRequestV1 {
                operation_key: ResourceOperationKey::new(format!("profile:submit:{index}"))?,
                demand: demand(index, expires_at)?,
            });
            let command = CommandRequest::new(
                CommandRequestId::new(self.next_command),
                revision + offset,
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(CUSTODIAN)),
                    resource_command(&ResourceCommandV1 {
                        subject: custodian(),
                        request,
                    })?,
                )
                .at_time(at),
            );
            self.next_command += 1;
            self.run.enqueue_command(at, 0, command)?;
        }
        Ok(())
    }

    /// Settles every boundary due by `at`, each at the earliest pending
    /// ingress, queueing the demand expiry wake after each (the host's duty,
    /// G-122). A retention acknowledgement is queued at the run's time, the
    /// archive boundary's, and a boundary cannot step past it, so it settles
    /// there before the operations boundary.
    fn settle_due(&mut self, at: SimTime) -> HostResult<()> {
        for _ in 0..256 {
            let Some(due) = self
                .run
                .pending_ingress()
                .map(|ingress| ingress.due_at)
                .filter(|due_at| *due_at <= at)
                .min()
            else {
                return Ok(());
            };
            self.run.settle_boundary(BoundaryRequest::at(due))?;
            if self.config.mix == Mix::Half {
                enqueue_resource_demand_expiry_wake(&mut self.run)?;
            }
        }
        Err("the operations boundary did not settle in 256 boundaries".into())
    }

    /// Finished advances that moved the cut, in order.
    pub fn moving_advances(&self) -> impl Iterator<Item = &AdvanceRecord> {
        self.advances
            .iter()
            .filter(|advance| advance.finished() && advance.cut_moved)
    }

    #[must_use]
    pub fn months_report(&self) -> Value {
        let months: BTreeSet<i64> = self
            .steps_by_month
            .keys()
            .chain(self.ordinary_by_month.keys())
            .copied()
            .collect();
        Value::Array(
            months
                .into_iter()
                .map(|month| {
                    let steps = self.steps_by_month.get(&month).copied().unwrap_or_default();
                    let ordinary = self
                        .ordinary_by_month
                        .get(&month)
                        .copied()
                        .unwrap_or_default();
                    json!({
                        "month": month,
                        "horizon_steps": steps,
                        "ordinary_commits": ordinary,
                        "archive_boundaries": steps + ordinary,
                    })
                })
                .collect(),
        )
    }
}

// ---------------------------------------------------------------------------
// The filter at a large size
// ---------------------------------------------------------------------------

/// What [`inflate_filter`] built.
#[derive(Clone, Debug)]
pub struct InflatedFilter {
    pub root: Option<String>,
    pub count: u64,
    pub added: u64,
    pub pages_written: u64,
    pub build_ms: f64,
}

/// Extends the filter at `root` (holding `count` keys) to `target` keys
/// with the crate's own insert, split and page encoding
/// ([`extend_resource_archive_filter`]), in batches. Each added key is the
/// `Outcome` entry of a rejected operation `profile:filtered:<i>`: the
/// first 128 bits of its lookup digest, the first 64 bits of
/// `request_digest`, applied `0`, exactly as a horizon build encodes it.
/// Pages are written to the store outside its counters.
pub fn inflate_filter(
    store: &MemoryStore,
    root: Option<String>,
    count: u64,
    target: u64,
    request_digest: &str,
) -> HostResult<InflatedFilter> {
    const BATCH: u64 = 20_000;
    let request = request_digest
        .get(..16)
        .ok_or("a request digest is too short")?;
    let started = Instant::now();
    let mut root = root;
    let mut count = count;
    let mut added = 0;
    let mut pages_written = 0;
    while count < target {
        let batch = (target - count).min(BATCH);
        let mut entries = Vec::with_capacity(batch as usize);
        for offset in 0..batch {
            let key = ResourceOperationKey::new(format!("profile:filtered:{}", count + offset))?;
            let digest =
                resource_archive_lookup_key_digest(&ResourceTerminalRecordKeyV1::Outcome(key))?;
            entries.push(format!("{}{request}0", &digest[..32]));
        }
        let extension = extend_resource_archive_filter(store, root.as_deref(), &entries)?;
        for (id, page) in &extension.pages {
            store.put_uncounted(
                RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
                id,
                serde_json::to_vec(page)?,
            );
        }
        pages_written += extension.pages.len() as u64;
        root = extension.root;
        count += extension.added;
        added += extension.added;
        if extension.added == 0 {
            return Err("a filter batch added no key".into());
        }
    }
    Ok(InflatedFilter {
        root,
        count,
        added,
        pages_written,
        build_ms: milliseconds(started),
    })
}

/// The run's resource root with the filter in force replaced by `root`
/// holding `count` keys: the state a run whose cuts had removed that many
/// `Outcome` keys would hold, for a restore.
pub fn with_filter(
    mut state: ResourceState,
    root: Option<String>,
    count: u64,
) -> HostResult<ResourceState> {
    let horizon = state
        .archive_horizon
        .as_mut()
        .ok_or("the root has no horizon state")?;
    if horizon.advance.is_some() {
        return Err("the filter is replaced only between advances".into());
    }
    horizon.filter_root = root;
    horizon.filter_count = if horizon.filter_root.is_some() {
        count
    } else {
        0
    };
    Ok(state)
}
