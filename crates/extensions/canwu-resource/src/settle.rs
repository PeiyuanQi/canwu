//! How the resource plugin settles the operations of one boundary (G-142).
//!
//! A boundary's lifecycle settlement first tries the fast path: each
//! operation checks its limits only ([`OperationChecks::Limits`]), the
//! records each packet left as archive candidates move aside after it, and
//! the whole root is validated once, at the end of the boundary, after
//! every record moved aside has been taken back. Allocation passes read the
//! demands of their requester from an index the settlement builds when it
//! starts ([`BoundarySettling::requesters`]); every build compares it with
//! the demands once per boundary (G-146). Neither the checks nor the
//! index is ever persisted: a root decoded, restored, or assembled by a
//! host starts with every operation validated in full and no index, as
//! before.
//!
//! **The per-operation path is production code.** When the fast attempt
//! fails in any way, the plugin settles the boundary again from its start
//! state on the per-operation path ([`OperationChecks::Named`]: a whole
//! validation after every operation, nothing moved aside, and no index:
//! every pass reads the demands themselves), and that settlement's result
//! is the boundary's, so that the failure names the first operation that
//! broke an invariant. Each such fallback leaves the run's host the plugin
//! host diagnostic
//! [`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`], a [`ResourceSettleFallback`]
//! the host reads with [`resource_settle_fallbacks`] and counts with
//! [`resource_settle_fallback_count`]. The diagnostics are per run: the
//! runtime keeps them beside the run's state, never in it, so they are not
//! saved, and a restored or forked run starts with none. Valid input never
//! falls back. A fallback whose settlement proposes means that the fast
//! path diverged from the per-operation path: that is a bug in the fast
//! path, and debug builds panic on it.
//!
//! The per-operation path of 0.32.0 itself (every operation validated in
//! full, nothing moved aside, no index, and no fallback) stays reachable
//! from this crate's unit tests only, through [`settle_path`]: the
//! differential tests settle the same runs on it, on the fast path, and on
//! the fallback forced on valid input, and require the same bytes.

use crate::{ResourceDemand, ResourceDemandId, ResourceError, ResourceOperationKey, ResourceState};
use canwu_api::{
    BoundaryHandlerKind, BoundaryId, KnowledgeHolderRef, PluginHostDiagnostic,
    PluginHostDiagnostics, SimTime, SimulationView,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The name of the plugin host diagnostic every fallback of the resource
/// lifecycle settlement leaves (G-142); its detail is a
/// [`ResourceSettleFallback`] in JSON, which [`resource_settle_fallbacks`]
/// decodes.
pub const RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC: &str = "canwu.resource.settle_fallback.v1";

/// One fallback of the resource plugin's lifecycle settlement
/// ([`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`]): a boundary whose fast attempt
/// failed, settled again from its start state with every operation
/// validated in full.
///
/// It is a plugin host diagnostic of the run that fell back (see
/// [`canwu_api::PluginHostDiagnostics`]): it never enters a snapshot, a
/// hash, or the simulation; it is not saved, and a restored or forked run
/// starts without it; and an exact replay of the boundary leaves the same
/// one again. `fast_attempt` depends on the build: a debug build ends the
/// fast attempt at the first operation whose whole validation fails, where
/// a release build reports the end-of-boundary validation, which names no
/// operation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceSettleFallback {
    /// The boundary that fell back.
    pub boundary_id: BoundaryId,
    /// The boundary's simulation time.
    pub at: SimTime,
    /// How the fast attempt failed. When the attempt failed before it
    /// compared its running byte count, and that count differed, the
    /// difference follows after `; ` (G-147).
    pub fast_attempt: String,
    /// The error the boundary failed with, which names the first operation
    /// that broke an invariant when one did. `None` when the settlement
    /// proposed: the fast path diverged from the per-operation path, a bug
    /// in the fast path, and the boundary took the per-operation result.
    pub failure: Option<String>,
}

impl ResourceSettleFallback {
    /// The fallback `diagnostic` records, when it is the resource plugin's
    /// [`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`].
    #[must_use]
    pub fn from_diagnostic(diagnostic: &PluginHostDiagnostic) -> Option<Self> {
        (diagnostic.plugin == crate::PLUGIN_NAME
            && diagnostic.kind == BoundaryHandlerKind::BoundarySystem
            && diagnostic.name == RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC)
            .then(|| serde_json::from_str(&diagnostic.detail).ok())
            .flatten()
    }
}

/// How many times the resource lifecycle settlement of the run whose host
/// diagnostics are `diagnostics` has fallen back: zero while every input is
/// valid. Read it from `Canwu::plugin_host_diagnostics` or
/// `CompactedCanwu::plugin_host_diagnostics`; it counts this run's
/// fallbacks since it was created, restored, or forked, and no other run's.
/// It counts only the resource plugin's diagnostics of that name, as
/// [`ResourceSettleFallback::from_diagnostic`] reads them, so another
/// plugin that records the same name never raises it. It is exact while
/// [`PluginHostDiagnostics::uncounted`] is zero.
#[must_use]
pub fn resource_settle_fallback_count(diagnostics: &PluginHostDiagnostics) -> u64 {
    diagnostics.count(crate::PLUGIN_NAME, RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC)
}

/// The latest fallbacks of the run whose host diagnostics are
/// `diagnostics`, oldest first, among the diagnostics the run keeps
/// ([`canwu_api::MAX_RETAINED_PLUGIN_HOST_DIAGNOSTICS`]).
#[must_use]
pub fn resource_settle_fallbacks(
    diagnostics: &PluginHostDiagnostics,
) -> Vec<ResourceSettleFallback> {
    diagnostics
        .recent()
        .filter_map(ResourceSettleFallback::from_diagnostic)
        .collect()
}

/// The name of the plugin host diagnostic a fast attempt leaves when its
/// reservation tally differs from a read of every reservation (G-145),
/// beside the fallback ([`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`]) the same
/// attempt then takes: a JSON object of the boundary id, its time, and the
/// difference. A quiet run has none; any one is a stop for review. Count
/// them with [`PluginHostDiagnostics::count`] under [`crate::PLUGIN_NAME`]
/// and this name, as [`resource_settle_fallback_count`] counts the
/// fallbacks.
///
/// **What it catches.** The tally is compared with a read of every
/// reservation once per boundary, at its end, whether or not the boundary
/// changed anything, and whenever it is dropped in the middle of the
/// boundary (a whole other root takes the root's place, or the tally fails
/// where the read does not), or dropped by the fallback with the root of an
/// attempt that failed before its end (an operation's error, or the end
/// validation; G-147). So, in every build, a
/// difference that lasts until the tally is dropped or the boundary ends is
/// counted under this name, once, whatever ends the fast attempt. A
/// difference that a later write to the same reservation corrects within
/// the boundary is not: a release build would need the read of every
/// reservation after every operation that the tally exists to avoid.
/// Such a difference is caught by the debug builds' compare at every
/// allocation pass and after every operation of the fast path, and by the
/// unit tests' property test, which compares the tally with the read after
/// every step, on its seeds that take a release build's route as well.
pub const RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC: &str =
    "canwu.resource.settle_tally_mismatch.v1";

/// The name of the plugin host diagnostic a fast attempt leaves when its
/// requester index differs from the root's demands (G-146), beside the
/// fallback ([`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`]) the same attempt then
/// takes, which reads no index: a JSON object of the boundary id, its time,
/// and the difference. A quiet run has none; any one is a stop for review.
/// Count them as [`RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`] says.
///
/// **What it catches.** The fast path chooses an allocation's candidates
/// from the index. Every build compares the index with the demands once per
/// boundary: after the boundary's last read of it, or, when the attempt
/// failed before that, just before the fallback. A difference that lasts
/// until then is counted under this name, once. One that is gone by then is
/// not, even when a pass read the index in between: a later write corrected
/// it, or the demand it concerned left the root (a cancel, an expiry, an
/// operation taken back). The debug builds' compare at every read catches
/// that one.
pub const RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC: &str =
    "canwu.resource.settle_index_mismatch.v1";

/// Leaves a tally mismatch, `difference`, of the boundary `context` settles,
/// for the run's host (see
/// [`RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`]).
pub(crate) fn note_tally_mismatch(
    view: &SimulationView<'_>,
    context: &canwu_api::BoundaryContext,
    difference: &str,
) {
    note_difference(
        view,
        context,
        RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC,
        difference,
    );
}

/// Leaves a requester index mismatch, `difference`, of the boundary
/// `context` settles, for the run's host (see
/// [`RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC`]).
pub(crate) fn note_index_mismatch(
    view: &SimulationView<'_>,
    context: &canwu_api::BoundaryContext,
    difference: &str,
) {
    note_difference(
        view,
        context,
        RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC,
        difference,
    );
}

/// Leaves `difference` under the diagnostic `name`.
fn note_difference(
    view: &SimulationView<'_>,
    context: &canwu_api::BoundaryContext,
    name: &str,
    difference: &str,
) {
    let detail = serde_json::json!({
        "boundary_id": context.boundary_id,
        "at": context.at,
        "difference": difference,
    });
    let kept = view.record_host_diagnostic(name, detail.to_string());
    debug_assert!(kept, "a {name} diagnostic was not recorded");
}

/// Leaves `fallback` for the run's host, through the boundary system's
/// `view`.
pub(crate) fn note_fallback(view: &SimulationView<'_>, fallback: &ResourceSettleFallback) {
    // A fallback always encodes: it holds strings, an id, and a time.
    if let Ok(detail) = serde_json::to_string(fallback) {
        let kept = view.record_host_diagnostic(RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC, detail);
        debug_assert!(kept, "G-142: a settlement fallback was not recorded");
    }
}

/// What each operation a boundary settles checks of the root it leaves.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum OperationChecks {
    /// The whole validation of the root after every operation: every caller
    /// but the plugin's lifecycle settlement.
    #[default]
    Full,
    /// Every limit the whole validation checks, each operation still taken
    /// back as `NoRoom(RootLimit)` exactly when the whole validation would
    /// refuse it for a limit. The plugin validates the whole root at the end
    /// of the boundary, and settles the boundary again with
    /// [`Self::Named`] when that, or anything else in the attempt, fails.
    /// Debug builds also run the whole validation after every operation and
    /// end the attempt on the first error it reports, so that a break a
    /// later operation repairs still fails the boundary there, as on
    /// 0.32.0.
    Limits,
    /// [`Self::Full`], and an error that is not a limit names the operation
    /// that left it: the plugin's fallback, which settles a boundary again
    /// from its start state when its fast attempt failed, so that the
    /// failure names the first operation that broke the invariant. Only
    /// this mode names operations.
    Named,
}

/// What the plugin keeps on the root it settles, for one boundary. Never
/// persisted, and equal to any other: two roots that hold the same records
/// are equal whatever their settlement keeps.
#[derive(Clone, Debug, Default)]
pub(crate) struct BoundarySettling {
    pub(crate) checks: OperationChecks,
    /// The attached demands of each requester, kept while the plugin's fast
    /// attempt settles a boundary; `None` otherwise. A requester without a
    /// demand has no entry.
    pub(crate) requesters: Option<BTreeMap<KnowledgeHolderRef, BTreeSet<ResourceDemandId>>>,
    /// Whether the boundary compared the index with the demands already
    /// ([`ResourceState::compare_requester_index`]), so that a difference
    /// is reported once (G-146).
    index_compared: bool,
    /// The requesters a demand of which left the index in this boundary
    /// (test builds only): an index read for one of them after that is
    /// counted ([`switch::Counts::index_reads_after_forget`]).
    #[cfg(test)]
    pub(crate) forgotten: BTreeSet<KnowledgeHolderRef>,
}

impl PartialEq for BoundarySettling {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for BoundarySettling {}

impl BoundarySettling {
    /// Notes that `demand` entered the state's demand map.
    pub(crate) fn note_demand(&mut self, demand: &ResourceDemand) {
        if let Some(index) = &mut self.requesters {
            index
                .entry(demand.requester.clone())
                .or_default()
                .insert(demand.id.clone());
        }
    }

    /// Puts demand `id` back under the requester it had when an operation
    /// started (`prior`, `None` when the state did not hold it), from the
    /// requester it has now (`current`), as an operation's take-back
    /// restores the demand map (G-144). Unlike [`Self::forget_demand`] it
    /// notes nothing: the take-back restores what was noted.
    pub(crate) fn restore_demand(
        &mut self,
        id: &ResourceDemandId,
        current: Option<&KnowledgeHolderRef>,
        prior: Option<&KnowledgeHolderRef>,
    ) {
        let Some(index) = &mut self.requesters else {
            return;
        };
        if let Some(requester) = current
            && let Some(ids) = index.get_mut(requester)
        {
            ids.remove(id);
            if ids.is_empty() {
                index.remove(requester);
            }
        }
        if let Some(requester) = prior {
            index
                .entry(requester.clone())
                .or_default()
                .insert(id.clone());
        }
    }

    /// Notes that `demand` left the state's demand map.
    pub(crate) fn forget_demand(&mut self, demand: &ResourceDemand) {
        if let Some(index) = &mut self.requesters
            && let Some(ids) = index.get_mut(&demand.requester)
        {
            ids.remove(&demand.id);
            #[cfg(test)]
            self.forgotten.insert(demand.requester.clone());
            if ids.is_empty() {
                index.remove(&demand.requester);
            }
        }
    }
}

impl ResourceState {
    /// Starts the plugin's settlement of one boundary on this state: each
    /// operation checks `checks`, and the fast attempt
    /// ([`OperationChecks::Limits`]) indexes the demands of each requester
    /// until the state is persisted. The fallback indexes nothing, so that a
    /// fault of the index cannot reach it (G-146).
    pub(crate) fn begin_boundary_settling(&mut self, checks: OperationChecks) {
        self.settling.checks = checks;
        self.settling.index_compared = false;
        // The running byte count (G-144) starts with the boundary's first
        // limit check, from the whole root; the reservation tally (G-145)
        // with its first allocation.
        self.undo.untrack();
        self.undo.drop_tally();
        self.undo.dropped_tally_mismatch = None;
        self.undo.dropped_count_mismatch = None;
        self.undo.compared_at_end = false;
        #[cfg(test)]
        self.settling.forgotten.clear();
        self.settling.requesters = (checks == OperationChecks::Limits).then(|| {
            let mut requesters = BTreeMap::<KnowledgeHolderRef, BTreeSet<ResourceDemandId>>::new();
            for demand in self.demands.values() {
                requesters
                    .entry(demand.requester.clone())
                    .or_default()
                    .insert(demand.id.clone());
            }
            #[cfg(test)]
            switch::open_index_gap(&mut requesters);
            requesters
        });
    }

    /// The attached demands of `requester`, in identity order, when the
    /// settlement indexes them; `None` when it does not, and the caller
    /// scans. Only the fast attempt reads the index: every other path scans
    /// even on a state that holds one (G-146). Debug builds check the index
    /// against the demands at every read.
    pub(crate) fn indexed_requester_demands(
        &self,
        requester: &KnowledgeHolderRef,
    ) -> Option<Vec<&ResourceDemand>> {
        if self.settling.checks != OperationChecks::Limits {
            return None;
        }
        let index = self.settling.requesters.as_ref()?;
        #[cfg(test)]
        if self.settling.forgotten.contains(requester) {
            switch::count(|counts| counts.index_reads_after_forget += 1);
        }
        let demands: Vec<_> = index
            .get(requester)
            .into_iter()
            .flatten()
            .filter_map(|id| self.demands.get(id))
            .collect();
        #[cfg(debug_assertions)]
        if !release_compares() {
            assert_eq!(
                demands.iter().map(|demand| &demand.id).collect::<Vec<_>>(),
                self.demands
                    .values()
                    .filter(|demand| &demand.requester == requester)
                    .map(|demand| &demand.id)
                    .collect::<Vec<_>>(),
                "the requester index differs from the attached demands"
            );
        }
        Some(demands)
    }

    /// How the requester index differs from the attached demands, in every
    /// build, once per boundary; `None` when it does not, when the state
    /// keeps no index, or when the boundary compared it already (G-146, see
    /// [`RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC`]).
    ///
    /// Every indexed id must be a demand of the requester it is under. A
    /// demand has one requester, so no two indexed ids are then the same
    /// demand, and as many ids as demands means every demand is indexed:
    /// one lookup a demand, and no second index.
    pub(crate) fn compare_requester_index(&mut self) -> Option<String> {
        let index = self.settling.requesters.as_ref()?;
        if std::mem::replace(&mut self.settling.index_compared, true) {
            return None;
        }
        let mut indexed = 0_usize;
        for (requester, ids) in index {
            let stray = ids.iter().find(|id| {
                self.demands
                    .get(*id)
                    .is_none_or(|demand| &demand.requester != requester)
            });
            if let Some(id) = stray {
                return Some(format!(
                    "the requester index lists demand `{}` under a requester whose demand the root does not hold",
                    id.as_str()
                ));
            }
            indexed += ids.len();
        }
        if indexed == self.demands.len() {
            return None;
        }
        self.demands
            .values()
            .find(|demand| {
                index
                    .get(&demand.requester)
                    .is_none_or(|ids| !ids.contains(&demand.id))
            })
            .map(|demand| {
                format!(
                    "the requester index holds {indexed} of {} demands and misses demand `{}`",
                    self.demands.len(),
                    demand.id.as_str()
                )
            })
    }
}

/// `error`, which an operation's whole validation returned, with the
/// operation `key` named in it.
pub(crate) fn naming_operation(error: ResourceError, key: &ResourceOperationKey) -> ResourceError {
    naming_step(error, &format!("resource operation `{}`", key.as_str()))
}

/// `error`, which the whole validation returned after `step` of the
/// boundary (an operation, the demand-expiry sweep, or a production output
/// batch), with `step` named in it.
pub(crate) fn naming_step(error: ResourceError, step: &str) -> ResourceError {
    let named = |detail: String| format!("{step} broke a resource invariant: {detail}");
    match error {
        ResourceError::InvalidIdentifier(detail) => ResourceError::InvalidIdentifier(named(detail)),
        ResourceError::InvalidDefinition(detail) => ResourceError::InvalidDefinition(named(detail)),
        ResourceError::NotFound(detail) => ResourceError::NotFound(named(detail)),
        ResourceError::VersionConflict(detail) => ResourceError::VersionConflict(named(detail)),
        ResourceError::Authority(detail) => ResourceError::Authority(named(detail)),
        ResourceError::Conservation(detail) => ResourceError::Conservation(named(detail)),
        ResourceError::Capacity(detail) => ResourceError::Capacity(named(detail)),
        ResourceError::LimitExceeded(detail) => ResourceError::LimitExceeded(named(detail)),
        ResourceError::MinimumUseful(detail) => ResourceError::MinimumUseful(named(detail)),
        ResourceError::ProtectedFloor(detail) => ResourceError::ProtectedFloor(named(detail)),
        ResourceError::InvalidLifecycle(detail) => ResourceError::InvalidLifecycle(named(detail)),
        ResourceError::IdempotencyConflict(detail) => {
            ResourceError::IdempotencyConflict(named(detail))
        }
        ResourceError::ArchiveBehindHorizon(detail) => {
            ResourceError::ArchiveBehindHorizon(named(detail))
        }
        error @ (ResourceError::InvalidRevision | ResourceError::Overflow) => {
            ResourceError::InvalidDefinition(named(error.to_string()))
        }
    }
}

/// The ids of `demands` that `index` (the due or the expiry index) holds at
/// or before `at`, in the order the index's range up to `at` lists them:
/// by instant, then by identity. `when` reads the instant a demand is
/// indexed under.
pub(crate) fn indexed_by_time(
    index: &BTreeMap<canwu_api::SimTime, BTreeSet<ResourceDemandId>>,
    demands: &[&ResourceDemand],
    at: canwu_api::SimTime,
    when: impl Fn(&ResourceDemand) -> canwu_api::SimTime,
) -> Vec<ResourceDemandId> {
    let mut found: Vec<_> = demands
        .iter()
        .map(|demand| (when(demand), &demand.id))
        .filter(|(instant, id)| {
            *instant <= at && index.get(instant).is_some_and(|ids| ids.contains(*id))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, id)| id.clone()).collect()
}

/// Which path the plugin's lifecycle settlement takes. Every build takes
/// [`Self::Fast`]; the others are reachable from this crate's unit tests
/// only.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SettlePath {
    /// The per-operation path of 0.32.0: every operation validated in full,
    /// nothing moved aside, no requester index, and no fallback.
    Old,
    /// The fast attempt, and the fallback when it fails.
    #[default]
    Fast,
    /// The fallback, forced: the boundary settles on
    /// [`OperationChecks::Named`] at once, with no requester index, as when
    /// its fast attempt failed, and leaves a fallback diagnostic.
    Named,
}

/// The path the plugin's lifecycle settlement takes: always
/// [`SettlePath::Fast`] outside this crate's unit tests.
#[cfg(not(test))]
#[inline]
pub(crate) const fn settle_path() -> SettlePath {
    SettlePath::Fast
}

#[cfg(test)]
pub(crate) use switch::settle_path;

/// Whether a debug build skips its whole validation after every operation
/// of the fast attempt, and so takes the route a release build takes:
/// always `false` outside this crate's unit tests.
#[cfg(all(debug_assertions, not(test)))]
#[inline]
pub(crate) const fn release_checks() -> bool {
    false
}

#[cfg(all(debug_assertions, test))]
pub(crate) use switch::release_checks;

/// Whether a unit test skips the compares only debug builds make of the
/// running count, the reservation tally, and the requester index, as a
/// release build does (G-146, G-147).
#[cfg(all(debug_assertions, not(test)))]
pub(crate) const fn release_compares() -> bool {
    false
}
#[cfg(test)]
pub(crate) use switch::release_compares;

/// Whether a unit test shifted the running byte count by a byte, to see
/// the boundary fall back: always `false` outside this crate's unit tests.
#[cfg(not(test))]
#[inline]
pub(crate) const fn running_bytes_shifted() -> bool {
    false
}

#[cfg(test)]
pub(crate) use switch::running_bytes_shifted;

/// Whether a unit test made the reservation tally differ at the end of each
/// boundary, to see the boundary fall back: always `false` outside this
/// crate's unit tests.
#[cfg(not(test))]
#[inline]
pub(crate) const fn reserved_tally_shifted() -> bool {
    false
}

#[cfg(test)]
pub(crate) use switch::reserved_tally_shifted;

/// Whether a unit test made the requester index miss a demand, to see the
/// boundary fall back: always `false` outside this crate's unit tests.
#[cfg(not(test))]
#[inline]
pub(crate) const fn index_gap_armed() -> bool {
    false
}

#[cfg(test)]
pub(crate) use switch::index_gap_armed;

/// The test-only switches and counters of the differential and rule tests.
/// They are thread-local, and the simulation settles a boundary on the
/// thread that asks for it, so a test sets and reads them for its own runs
/// only. The fallbacks are not among them: a test reads each run's own
/// host diagnostics.
#[cfg(test)]
pub(crate) mod switch {
    use super::{OperationChecks, SettlePath};
    use crate::{ResourceDemandId, ResourceOperationKey, ResourceState};
    use canwu_api::KnowledgeHolderRef;
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};

    /// How an armed fault breaks an invariant that no limit covers.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Fault {
        /// A dirty demand that names no demand, in the live root.
        DanglingDirtyDemand,
        /// A forged semantic digest on the operation's own outcome, a
        /// record that moves aside after its packet.
        ForgedOutcomeDigest,
        /// The operation fails after its own writes and before its outcome
        /// is recorded, so the root is left half written and does not
        /// encode (G-147).
        StopsMidway,
        /// The operation fails right after its outcome is recorded: the root
        /// is half written, and encodes (G-147).
        StopsRecorded,
    }

    /// What the settlements of one counted stretch did.
    #[derive(Clone, Debug, Default)]
    pub(crate) struct Counts {
        /// Records moved aside after a packet.
        pub(crate) seals: u64,
        /// Records a later packet of the boundary took back, the end of the
        /// boundary's taking back of the rest not counted.
        pub(crate) take_backs: u64,
        /// Operation checks, by mode.
        pub(crate) full: u64,
        pub(crate) limits: u64,
        pub(crate) named: u64,
        /// Reads of the requester index for a requester a demand of which
        /// left the index earlier in the same boundary (moved aside,
        /// detached or archived).
        pub(crate) index_reads_after_forget: u64,
        /// Operations the undo log took back (G-144), by route: a
        /// rejection, a room shortage, and the `LimitExceeded` take-back.
        pub(crate) log_rollbacks_apply: u64,
        pub(crate) log_rollbacks_room: u64,
        pub(crate) log_rollbacks_limit: u64,
        /// Operations a whole-root copy took back.
        pub(crate) copy_rollbacks: u64,
        /// Running byte counts counted from the whole root (G-144, stage
        /// 2): one per boundary of the fast path, and one per root the
        /// debug builds' whole-root settlement checks it against.
        pub(crate) running_counts_from_whole: u64,
        /// Allocation remainders read from the requester index (G-145,
        /// fix 1): on the fast path only.
        pub(crate) remainder_index_reads: u64,
    }

    thread_local! {
        static PATH: Cell<SettlePath> = const { Cell::new(SettlePath::Fast) };
        static RELEASE_CHECKS: Cell<bool> = const { Cell::new(false) };
        static RELEASE_COMPARES: Cell<bool> = const { Cell::new(false) };
        static COPY_ROLLBACK: Cell<bool> = const { Cell::new(false) };
        static RUNNING_SHIFT: Cell<bool> = const { Cell::new(false) };
        static TALLY_SHIFT: Cell<bool> = const { Cell::new(false) };
        static MISSED_NOTES: Cell<u32> = const { Cell::new(0) };
        static INDEX_POISON: Cell<bool> = const { Cell::new(false) };
        static FAILED_COUNTS: Cell<u32> = const { Cell::new(0) };
        static MEASURED: RefCell<Option<Vec<(ResourceOperationKey, usize)>>> =
            const { RefCell::new(None) };
        static FAULT: RefCell<Option<(ResourceOperationKey, Fault)>> = const { RefCell::new(None) };
        static INDEX_GAP: RefCell<Option<ResourceDemandId>> = const { RefCell::new(None) };
        static COUNTS: RefCell<Counts> = RefCell::new(Counts::default());
    }

    /// Bumps this thread's counts; nothing while the fault sweep settles a
    /// copy ([`crate::undo::sweep`]).
    pub(crate) fn count(bump: impl FnOnce(&mut Counts)) {
        if crate::undo::sweep::sweeping() {
            return;
        }
        COUNTS.with(|counts| bump(&mut counts.borrow_mut()));
    }

    /// Whether the fast path takes its operations back with a whole-root
    /// copy instead of the undo log on this thread (G-144).
    pub(crate) fn copy_rollback() -> bool {
        COPY_ROLLBACK.with(Cell::get)
    }

    /// Runs `run` with the fast path's operations taken back by a
    /// whole-root copy when `copy` holds, as before G-144.
    pub(crate) fn with_copy_rollback<T>(copy: bool, run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                COPY_ROLLBACK.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(COPY_ROLLBACK.with(|cell| cell.replace(copy)));
        run()
    }

    /// Whether this thread skips the compares of the running count, the
    /// reservation tally, and the requester index that debug builds make at
    /// every allocation pass and after every operation of the fast path
    /// (G-146, G-147).
    pub(crate) fn release_compares() -> bool {
        RELEASE_COMPARES.with(Cell::get)
    }

    /// Runs `run` without those compares, as a release build settles: a
    /// tally, a count, or an index that goes wrong is found only where every
    /// build compares it.
    pub(crate) fn with_release_compares<T>(run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                RELEASE_COMPARES.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(RELEASE_COMPARES.with(|cell| cell.replace(true)));
        run()
    }

    /// Whether the running byte count is compared one byte off at the end
    /// of each boundary on this thread.
    pub(crate) fn running_bytes_shifted() -> bool {
        RUNNING_SHIFT.with(Cell::get)
    }

    /// Runs `run` with the running byte count compared one byte off at the
    /// end of each boundary, so that the fast attempt fails as a release
    /// build's mismatch would.
    pub(crate) fn with_running_bytes_shifted<T>(run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                RUNNING_SHIFT.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(RUNNING_SHIFT.with(|cell| cell.replace(true)));
        run()
    }

    /// Whether the reservation tally is compared as differing at the end of
    /// each boundary on this thread (G-145).
    pub(crate) fn reserved_tally_shifted() -> bool {
        TALLY_SHIFT.with(Cell::get)
    }

    /// Runs `run` with the reservation tally compared as differing at the
    /// end of each boundary that keeps one, so that the fast attempt fails
    /// as a release build's mismatch would.
    pub(crate) fn with_reserved_tally_shifted<T>(run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                TALLY_SHIFT.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(TALLY_SHIFT.with(|cell| cell.replace(true)));
        run()
    }

    /// Whether the running count being counted fails, as armed by
    /// [`with_failed_count`]: once, then never again.
    pub(crate) fn fail_count() -> bool {
        FAILED_COUNTS.with(|cell| {
            let armed = cell.get();
            cell.set(armed.saturating_sub(1));
            armed > 0
        })
    }

    /// Runs `run` with the next running count failing where the split copy
    /// counts (review r2, nit 3: the count's own drop site). `run` must
    /// count.
    pub(crate) fn with_failed_count<T>(run: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                FAILED_COUNTS.with(|cell| cell.set(0));
            }
        }
        FAILED_COUNTS.with(|cell| cell.set(1));
        let _reset = Reset;
        let ran = run();
        assert_eq!(
            FAILED_COUNTS.with(Cell::get),
            0,
            "the failed count was armed for a count that never came"
        );
        ran
    }

    /// What a poisoned requester index adds to the remainder an allocation
    /// reads from it ([`with_requester_index_poisoned`]): nothing unless
    /// poisoned.
    pub(crate) fn requester_index_poison() -> u64 {
        if INDEX_POISON.with(Cell::get) {
            1_000_000
        } else {
            0
        }
    }

    /// Runs `run` with the requester index poisoned for the allocations'
    /// remainder: every remainder read from the index is a million too
    /// high (CM Design, fix round 1: the fallback never reads it there).
    pub(crate) fn with_requester_index_poisoned<T>(run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                INDEX_POISON.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(INDEX_POISON.with(|cell| cell.replace(true)));
        run()
    }

    /// Whether [`with_index_gap`] is armed on this thread.
    pub(crate) fn index_gap_armed() -> bool {
        INDEX_GAP.with(|cell| cell.borrow().is_some())
    }

    /// Takes the demand [`with_index_gap`] names out of `requesters`.
    pub(crate) fn open_index_gap(
        requesters: &mut BTreeMap<KnowledgeHolderRef, BTreeSet<ResourceDemandId>>,
    ) {
        INDEX_GAP.with(|cell| {
            if let Some(id) = cell.borrow().as_ref() {
                requesters.retain(|_, ids| {
                    ids.remove(id);
                    !ids.is_empty()
                });
            }
        });
    }

    /// Runs `run` with the requester index of every boundary that starts in
    /// it missing demand `id` (G-146, CM Design's exit).
    pub(crate) fn with_index_gap<T>(id: ResourceDemandId, run: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                INDEX_GAP.with(|cell| *cell.borrow_mut() = None);
            }
        }
        INDEX_GAP.with(|cell| *cell.borrow_mut() = Some(id));
        let _reset = Reset;
        run()
    }

    /// Whether the write being noted misses its note, as armed by
    /// [`with_missed_note`]: once, then never again.
    pub(crate) fn miss_note() -> bool {
        MISSED_NOTES.with(|cell| {
            let armed = cell.get();
            cell.set(armed.saturating_sub(1));
            armed > 0
        })
    }

    /// Runs `run` with one note missed (G-145, CM Design's fault hook): the
    /// first write in it to the map the reservation tally reads, while a
    /// tally is kept, keeps its prior value for the undo log but neither
    /// marks the key for the tally nor touches it for the running count.
    /// `run` must make such a write.
    pub(crate) fn with_missed_note<T>(run: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                MISSED_NOTES.with(|cell| cell.set(0));
            }
        }
        MISSED_NOTES.with(|cell| cell.set(1));
        let _reset = Reset;
        let ran = run();
        assert_eq!(
            MISSED_NOTES.with(Cell::get),
            0,
            "the missed note was armed for a write that never came"
        );
        ran
    }

    /// Notes the root size an operation's check measures against the cap,
    /// while [`measured`] runs; nothing in a fault sweep's copy.
    pub(crate) fn note_measured(state: &ResourceState, key: &ResourceOperationKey) {
        if crate::undo::sweep::sweeping() || MEASURED.with(|cell| cell.borrow().is_none()) {
            return;
        }
        // A root that does not count is refused by its check.
        let Ok(bytes) = state.encoded_root_bytes_by_copy() else {
            return;
        };
        MEASURED.with(|cell| {
            if let Some(sizes) = cell.borrow_mut().as_mut() {
                sizes.push((key.clone(), bytes));
            }
        });
    }

    /// Runs `run`, and returns the root size each operation check of its
    /// settlements measured, by operation key, in order.
    pub(crate) fn measured<T>(run: impl FnOnce() -> T) -> (T, Vec<(ResourceOperationKey, usize)>) {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                MEASURED.with(|cell| *cell.borrow_mut() = None);
            }
        }
        MEASURED.with(|cell| *cell.borrow_mut() = Some(Vec::new()));
        let _reset = Reset;
        let result = run();
        let sizes = MEASURED.with(|cell| cell.borrow_mut().take().unwrap_or_default());
        (result, sizes)
    }

    /// Counts one operation check in `checks`.
    pub(crate) fn count_check(checks: OperationChecks) {
        count(|counts| match checks {
            OperationChecks::Full => counts.full += 1,
            OperationChecks::Limits => counts.limits += 1,
            OperationChecks::Named => counts.named += 1,
        });
    }

    /// What this thread's settlements did so far in the current counted
    /// stretch.
    pub(crate) fn snapshot() -> Counts {
        COUNTS.with(|counts| counts.borrow().clone())
    }

    /// Runs `run` and returns what its settlements did on this thread.
    pub(crate) fn counted<T>(run: impl FnOnce() -> T) -> (T, Counts) {
        COUNTS.with(|counts| *counts.borrow_mut() = Counts::default());
        let result = run();
        (result, COUNTS.with(RefCell::take))
    }

    /// The path the plugin's lifecycle settlement takes on this thread.
    pub(crate) fn settle_path() -> SettlePath {
        PATH.with(Cell::get)
    }

    /// Runs `run` with the plugin's lifecycle settlement on `path`.
    pub(crate) fn with_path<T>(path: SettlePath, run: impl FnOnce() -> T) -> T {
        struct Reset(SettlePath);
        impl Drop for Reset {
            fn drop(&mut self) {
                PATH.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(PATH.with(|cell| cell.replace(path)));
        run()
    }

    /// Whether a debug build skips its whole validation after every
    /// operation of the fast attempt on this thread.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub(crate) fn release_checks() -> bool {
        RELEASE_CHECKS.with(Cell::get)
    }

    /// Runs `run` with the fast attempt on the route a release build takes
    /// when `release` holds: the limit check after each operation, and no
    /// whole validation until the end of the boundary.
    pub(crate) fn with_release_checks<T>(release: bool, run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                RELEASE_CHECKS.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(RELEASE_CHECKS.with(|cell| cell.replace(release)));
        run()
    }

    /// Runs `run` with `fault` armed: every operation settled under `key`
    /// breaks an invariant that no limit covers, after it applies.
    pub(crate) fn with_fault<T>(
        key: ResourceOperationKey,
        fault: Fault,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                FAULT.with(|cell| *cell.borrow_mut() = None);
            }
        }
        FAULT.with(|cell| *cell.borrow_mut() = Some((key, fault)));
        let _reset = Reset;
        run()
    }

    /// Fails the operation under `key` before its outcome is recorded when
    /// [`Fault::StopsMidway`] is armed for it.
    pub(crate) fn stop_midway(key: &ResourceOperationKey) -> Result<(), crate::ResourceError> {
        stop_at(key, Fault::StopsMidway)
    }

    /// Fails the operation under `key` right after its outcome is recorded
    /// when [`Fault::StopsRecorded`] is armed for it.
    pub(crate) fn stop_recorded(key: &ResourceOperationKey) -> Result<(), crate::ResourceError> {
        stop_at(key, Fault::StopsRecorded)
    }

    fn stop_at(key: &ResourceOperationKey, point: Fault) -> Result<(), crate::ResourceError> {
        let armed = FAULT.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|(armed, fault)| armed == key && *fault == point)
        });
        if armed {
            return Err(crate::ResourceError::InvalidDefinition(
                "the operation was stopped midway by a unit test".to_owned(),
            ));
        }
        Ok(())
    }

    /// Breaks an invariant of `state` when a fault is armed for `key`, one
    /// that only the whole validation refuses.
    pub(crate) fn inject_fault(state: &mut ResourceState, key: &ResourceOperationKey) {
        let armed = FAULT.with(|cell| {
            cell.borrow()
                .as_ref()
                .filter(|(armed, _)| armed == key)
                .map(|(_, fault)| *fault)
        });
        match armed {
            // Raised earlier, by [`stop_midway`] and [`stop_recorded`].
            Some(Fault::StopsMidway | Fault::StopsRecorded) => {}
            Some(Fault::DanglingDirtyDemand) => {
                state.undo.dirty_demands.insert(
                    &mut state.dirty_demands,
                    crate::ResourceDemandId::new("g142:fault:no-such-demand")
                        .expect("the fault's demand id is valid"),
                );
            }
            Some(Fault::ForgedOutcomeDigest) => {
                if let Some(outcome) = state.undo.outcomes.get_mut(&mut state.outcomes, key) {
                    outcome.semantic_digest = "0".repeat(64);
                }
            }
            None => {}
        }
    }
}
