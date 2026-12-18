//! How the resource plugin settles the operations of one boundary (G-142).
//!
//! A boundary's lifecycle settlement first tries the fast path: each
//! operation checks its limits only ([`OperationChecks::Limits`]), the
//! records each packet left as archive candidates move aside after it, and
//! the whole root is validated once, at the end of the boundary, after
//! every record moved aside has been taken back. Allocation passes read the
//! demands of their requester from an index the settlement builds when it
//! starts ([`BoundarySettling::requesters`]). Neither the checks nor the
//! index is ever persisted: a root decoded, restored, or assembled by a
//! host starts with every operation validated in full and no index, as
//! before.
//!
//! **The per-operation path is production code.** When the fast attempt
//! fails in any way, the plugin settles the boundary again from its start
//! state on the per-operation path ([`OperationChecks::Named`]: a whole
//! validation after every operation and nothing moved aside, with the
//! index), and that settlement's result is the boundary's, so that the
//! failure names the first operation that broke an invariant. Each such
//! fallback leaves the run's host the plugin host diagnostic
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
    /// How the fast attempt failed.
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
    /// The attached demands of each requester, kept while the plugin
    /// settles a boundary; `None` otherwise. A requester without a demand
    /// has no entry. It sits in the state, so each operation's rollback copy
    /// and byte count copy it as well: two copies of D ids an operation,
    /// small beside what those copies already cost.
    pub(crate) requesters: Option<BTreeMap<KnowledgeHolderRef, BTreeSet<ResourceDemandId>>>,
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
    /// operation checks `checks`, and, with `index`, the demands of each
    /// requester are indexed until the state is persisted.
    pub(crate) fn begin_boundary_settling(&mut self, checks: OperationChecks, index: bool) {
        self.settling.checks = checks;
        #[cfg(test)]
        self.settling.forgotten.clear();
        self.settling.requesters = index.then(|| {
            let mut requesters = BTreeMap::<KnowledgeHolderRef, BTreeSet<ResourceDemandId>>::new();
            for demand in self.demands.values() {
                requesters
                    .entry(demand.requester.clone())
                    .or_default()
                    .insert(demand.id.clone());
            }
            requesters
        });
    }

    /// The attached demands of `requester`, in identity order, when the
    /// settlement indexes them; `None` when it does not, and the caller
    /// scans. Debug builds check the index against the demands.
    pub(crate) fn indexed_requester_demands(
        &self,
        requester: &KnowledgeHolderRef,
    ) -> Option<Vec<&ResourceDemand>> {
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
        debug_assert_eq!(
            demands.iter().map(|demand| &demand.id).collect::<Vec<_>>(),
            self.demands
                .values()
                .filter(|demand| &demand.requester == requester)
                .map(|demand| &demand.id)
                .collect::<Vec<_>>(),
            "the requester index differs from the attached demands"
        );
        Some(demands)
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
    /// [`OperationChecks::Named`] at once, as when its fast attempt failed,
    /// and leaves a fallback diagnostic.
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

/// Whether the plugin settles on the per-operation path of 0.32.0.
#[inline]
pub(crate) fn old_path() -> bool {
    settle_path() == SettlePath::Old
}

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

/// The test-only switches and counters of the differential and rule tests.
/// They are thread-local, and the simulation settles a boundary on the
/// thread that asks for it, so a test sets and reads them for its own runs
/// only. The fallbacks are not among them: a test reads each run's own
/// host diagnostics.
#[cfg(test)]
pub(crate) mod switch {
    use super::{OperationChecks, SettlePath};
    use crate::{ResourceOperationKey, ResourceState};
    use std::cell::{Cell, RefCell};

    /// How an armed fault breaks an invariant that no limit covers.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Fault {
        /// A dirty demand that names no demand, in the live root.
        DanglingDirtyDemand,
        /// A forged semantic digest on the operation's own outcome, a
        /// record that moves aside after its packet.
        ForgedOutcomeDigest,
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
    }

    thread_local! {
        static PATH: Cell<SettlePath> = const { Cell::new(SettlePath::Fast) };
        static RELEASE_CHECKS: Cell<bool> = const { Cell::new(false) };
        static FAULT: RefCell<Option<(ResourceOperationKey, Fault)>> = const { RefCell::new(None) };
        static COUNTS: RefCell<Counts> = RefCell::new(Counts::default());
    }

    /// Bumps this thread's counts.
    pub(crate) fn count(bump: impl FnOnce(&mut Counts)) {
        COUNTS.with(|counts| bump(&mut counts.borrow_mut()));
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
            Some(Fault::DanglingDirtyDemand) => {
                state.dirty_demands.insert(
                    crate::ResourceDemandId::new("g142:fault:no-such-demand")
                        .expect("the fault's demand id is valid"),
                );
            }
            Some(Fault::ForgedOutcomeDigest) => {
                if let Some(outcome) = state.outcomes.get_mut(key) {
                    outcome.semantic_digest = "0".repeat(64);
                }
            }
            None => {}
        }
    }
}
