//! The per-operation undo log (G-144, stage 1).
//!
//! One call of `ResourceState::settle_operation_measured` is one operation.
//! On the plugin's fast path ([`crate::settle::OperationChecks::Limits`]) it
//! no longer copies the whole root to take the operation back. It records,
//! while the operation runs, the prior value of everything it writes, and a
//! take-back (a rejection, a room shortage, or the `LimitExceeded` take-back)
//! restores exactly those values.
//!
//! - **Key-level log** ([`KeyLog`], [`SetLog`], [`IndexLog`]) for the maps
//!   that grow with the open demands or the passes: the record maps, the
//!   due, expiry and reservation indexes, `dirty_demands`,
//!   `active_transfers`, the two terminal archive queues,
//!   `custodian_accounts` and `access_grants`. Every write to one of them
//!   goes through the log's own methods, which note the prior value of the
//!   key the first time an operation writes it. Outside an operation the log
//!   is inactive and its methods write through.
//! - **Whole-field copy** ([`FieldsAtEntry`]) of every other persisted field
//!   (the scalars, the ledgers, the run budget, the lease and participant
//!   books, the report and observation maps, the archive head, receipts and
//!   handles, definitions, units, the continuation and identity
//!   declarations, the horizon), taken when the operation starts.
//! - **Not logged:** the requester index (`settling.requesters`), which a
//!   take-back restores from each restored demand's prior value, and
//!   `partition_probes`, which every copy of a root shares on purpose.
//!
//! The log is never state: it is not serialized, hashed, or compared, and a
//! clone of a root (a fork, a decoded, restored, or assembled root) has an
//! empty, inactive log. The fallback ([`crate::settle::OperationChecks::Named`]),
//! the whole validation of every other caller (`OperationChecks::Full`), and
//! 0.32.0's path in the unit tests keep the whole-root copy (CM Design,
//! `<CMD-1>`).
//!
//! Debug builds keep the copy as a shadow beside the log: after every
//! take-back the restored root must equal it, by its canonical bytes, by
//! equality, and by its requester index; and after every operation that
//! settles, the log applied to a copy of the result must give the shadow
//! back (the end-point rollback), so that a write the log missed fails the
//! suite that made it.

use crate::reserved_tally::ReservedTally;
use crate::running_bytes::{IndexTouched, RunningBytes, Touched};
use crate::{
    ResourceAccessGrantId, ResourceAccessGrantRecordV1, ResourceAccount, ResourceAccountId,
    ResourceAllocationLeg, ResourceAllocationLegId, ResourceConsumption, ResourceConsumptionId,
    ResourceDemand, ResourceDemandId, ResourceFulfillment, ResourceFulfillmentId, ResourceLoss,
    ResourceLossId, ResourceOperationKey, ResourceOperationOutcome, ResourceReservation,
    ResourceReservationId, ResourceState, ResourceTerminalRecordKeyV1, ResourceTransfer,
    ResourceTransferId,
};
use canwu_api::{KnowledgeHolderRef, SimTime};
use std::collections::{BTreeMap, BTreeSet};

/// The prior values of the entries of one keyed map that the current
/// operation wrote: `None` for a key the map did not hold. Inactive (`None`)
/// outside an operation.
pub(crate) struct KeyLog<K, V> {
    prior: Option<BTreeMap<K, Option<V>>>,
    /// The keys written since the running byte count last counted them
    /// (stage 2), while the root keeps one: in and between operations.
    touched: Option<BTreeSet<K>>,
    /// The keys written since the reservation tally last read them (G-145),
    /// while the root keeps one: the reservations' log only.
    marked: Option<BTreeSet<K>>,
}

impl<K, V> Default for KeyLog<K, V> {
    fn default() -> Self {
        Self {
            prior: None,
            touched: None,
            marked: None,
        }
    }
}

impl<K: Ord + Clone, V: Clone> KeyLog<K, V> {
    fn begin(&mut self) {
        self.prior = Some(BTreeMap::new());
    }

    fn end(&mut self) {
        self.prior = None;
    }

    fn clear(&mut self) {
        if let Some(prior) = &mut self.prior {
            prior.clear();
        }
    }

    fn track(&mut self) {
        self.touched = Some(BTreeSet::new());
    }

    fn untrack(&mut self) {
        self.touched = None;
    }

    /// The keys written since the last call, the tracking kept on.
    fn take_touched(&mut self) -> BTreeSet<K> {
        self.touched
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Notes `keys` as touched again, while the tracking is on.
    fn touch_again(&mut self, keys: &BTreeSet<K>) {
        if let Some(touched) = &mut self.touched {
            touched.extend(keys.iter().cloned());
        }
    }

    /// Starts marking written keys for a tally of the map (G-145).
    pub(crate) fn mark(&mut self) {
        self.marked = Some(BTreeSet::new());
    }

    /// Stops marking written keys.
    pub(crate) fn unmark(&mut self) {
        self.marked = None;
    }

    /// The keys written since the last call, the marking kept on.
    pub(crate) fn take_marked(&mut self) -> BTreeSet<K> {
        self.marked.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Before the operation is taken back on the log: every key it wrote is
    /// touched and marked again, since the take-back writes it once more
    /// (its prior value) and a count or a tally may have read it since.
    fn retouch(&mut self) {
        let Some(prior) = &self.prior else {
            return;
        };
        if let Some(touched) = &mut self.touched {
            touched.extend(prior.keys().cloned());
        }
        if let Some(marked) = &mut self.marked {
            marked.extend(prior.keys().cloned());
        }
    }

    /// Notes the value `map` holds under `key` before a write, the first
    /// time the operation writes it, and the key as touched for the running
    /// byte count and marked for the tally.
    fn note(&mut self, map: &BTreeMap<K, V>, key: &K) {
        // A unit test may make one write of the tallied map miss its note,
        // to see who finds the drift (G-145, CM Design).
        #[cfg(test)]
        if self.marked.is_some() && crate::settle::switch::miss_note() {
            if let Some(prior) = &mut self.prior {
                trip();
                if !prior.contains_key(key) {
                    prior.insert(key.clone(), map.get(key).cloned());
                }
            }
            return;
        }
        if let Some(touched) = &mut self.touched
            && !touched.contains(key)
        {
            touched.insert(key.clone());
        }
        if let Some(marked) = &mut self.marked
            && !marked.contains(key)
        {
            marked.insert(key.clone());
        }
        if let Some(prior) = &mut self.prior {
            trip();
            if !prior.contains_key(key) {
                prior.insert(key.clone(), map.get(key).cloned());
            }
        }
    }

    /// `map.insert(key, value)`, logged.
    pub(crate) fn insert(&mut self, map: &mut BTreeMap<K, V>, key: K, value: V) -> Option<V> {
        self.note(map, &key);
        map.insert(key, value)
    }

    /// `map.remove(key)`, logged when it removes anything.
    pub(crate) fn remove(&mut self, map: &mut BTreeMap<K, V>, key: &K) -> Option<V> {
        if map.contains_key(key) {
            self.note(map, key);
        }
        map.remove(key)
    }

    /// `map.get_mut(key)`, logged when the key is there: the caller may
    /// write the value through the reference.
    pub(crate) fn get_mut<'m>(
        &mut self,
        map: &'m mut BTreeMap<K, V>,
        key: &K,
    ) -> Option<&'m mut V> {
        if map.contains_key(key) {
            self.note(map, key);
        }
        map.get_mut(key)
    }

    /// `map.entry(key).or_default()`, logged.
    pub(crate) fn entry_or_default<'m>(&mut self, map: &'m mut BTreeMap<K, V>, key: K) -> &'m mut V
    where
        V: Default,
    {
        self.note(map, &key);
        map.entry(key).or_default()
    }

    /// `map.retain(keep)`, logging each entry it removes. `keep` is called
    /// once per entry.
    pub(crate) fn retain(
        &mut self,
        map: &mut BTreeMap<K, V>,
        mut keep: impl FnMut(&K, &V) -> bool,
    ) {
        if self.prior.is_none() && self.touched.is_none() && self.marked.is_none() {
            map.retain(|key, value| keep(key, value));
            return;
        }
        let removed: Vec<K> = map
            .iter()
            .filter(|(key, value)| !keep(key, value))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &removed {
            self.note(map, key);
            map.remove(key);
        }
    }

    /// Restores every logged key of `map`, calling `each` with the key, its
    /// current value, and its prior value first.
    fn apply_with(
        &self,
        map: &mut BTreeMap<K, V>,
        mut each: impl FnMut(&K, Option<&V>, Option<&V>),
    ) {
        let Some(prior) = &self.prior else {
            return;
        };
        for (key, value) in prior {
            each(key, map.get(key), value.as_ref());
            match value {
                Some(value) => {
                    map.insert(key.clone(), value.clone());
                }
                None => {
                    map.remove(key);
                }
            }
        }
    }

    fn apply(&self, map: &mut BTreeMap<K, V>) {
        self.apply_with(map, |_, _, _| {});
    }

    #[cfg(any(debug_assertions, test))]
    fn logged(&self) -> usize {
        self.prior.as_ref().map_or(0, BTreeMap::len)
    }
}

/// The prior membership of the keys of one set that the current operation
/// wrote. Inactive outside an operation.
pub(crate) struct SetLog<K> {
    prior: Option<BTreeMap<K, bool>>,
    /// The keys written since the running byte count last counted them.
    touched: Option<BTreeSet<K>>,
}

impl<K> Default for SetLog<K> {
    fn default() -> Self {
        Self {
            prior: None,
            touched: None,
        }
    }
}

impl<K: Ord + Clone> SetLog<K> {
    fn begin(&mut self) {
        self.prior = Some(BTreeMap::new());
    }

    fn end(&mut self) {
        self.prior = None;
    }

    fn clear(&mut self) {
        if let Some(prior) = &mut self.prior {
            prior.clear();
        }
    }

    fn track(&mut self) {
        self.touched = Some(BTreeSet::new());
    }

    fn untrack(&mut self) {
        self.touched = None;
    }

    fn take_touched(&mut self) -> BTreeSet<K> {
        self.touched
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    fn touch_again(&mut self, keys: &BTreeSet<K>) {
        if let Some(touched) = &mut self.touched {
            touched.extend(keys.iter().cloned());
        }
    }

    /// As [`KeyLog`]'s: every key the operation wrote is touched again.
    fn retouch(&mut self) {
        if let (Some(prior), Some(touched)) = (&self.prior, &mut self.touched) {
            touched.extend(prior.keys().cloned());
        }
    }

    fn note(&mut self, set: &BTreeSet<K>, key: &K) {
        if let Some(touched) = &mut self.touched
            && !touched.contains(key)
        {
            touched.insert(key.clone());
        }
        if let Some(prior) = &mut self.prior {
            trip();
            if !prior.contains_key(key) {
                prior.insert(key.clone(), set.contains(key));
            }
        }
    }

    /// `set.insert(key)`, logged.
    pub(crate) fn insert(&mut self, set: &mut BTreeSet<K>, key: K) -> bool {
        self.note(set, &key);
        set.insert(key)
    }

    /// `set.remove(key)`, logged when it removes anything.
    pub(crate) fn remove(&mut self, set: &mut BTreeSet<K>, key: &K) -> bool {
        if set.contains(key) {
            self.note(set, key);
        }
        set.remove(key)
    }

    fn apply(&self, set: &mut BTreeSet<K>) {
        let Some(prior) = &self.prior else {
            return;
        };
        for (key, held) in prior {
            if *held {
                set.insert(key.clone());
            } else {
                set.remove(key);
            }
        }
    }

    #[cfg(any(debug_assertions, test))]
    fn logged(&self) -> usize {
        self.prior.as_ref().map_or(0, BTreeMap::len)
    }
}

/// The prior state of an index of sets keyed by instant (the due and the
/// expiry index), logged member by member: a set can hold every open demand,
/// so the log never copies one whole. It notes whether each instant it
/// wrote was a key, and whether each member it wrote was in its set.
pub(crate) struct IndexLog<T, K> {
    prior: Option<IndexPrior<T, K>>,
    /// The instants and members written since the running byte count last
    /// counted them.
    touched: Option<IndexTouched<T, K>>,
}

struct IndexPrior<T, K> {
    keys: BTreeMap<T, bool>,
    members: BTreeMap<(T, K), bool>,
}

impl<T, K> Default for IndexLog<T, K> {
    fn default() -> Self {
        Self {
            prior: None,
            touched: None,
        }
    }
}

impl<T: Ord + Clone, K: Ord + Clone> IndexLog<T, K> {
    fn begin(&mut self) {
        self.prior = Some(IndexPrior {
            keys: BTreeMap::new(),
            members: BTreeMap::new(),
        });
    }

    fn end(&mut self) {
        self.prior = None;
    }

    fn clear(&mut self) {
        if let Some(prior) = &mut self.prior {
            prior.keys.clear();
            prior.members.clear();
        }
    }

    fn track(&mut self) {
        self.touched = Some(IndexTouched::default());
    }

    fn untrack(&mut self) {
        self.touched = None;
    }

    fn take_touched(&mut self) -> IndexTouched<T, K> {
        self.touched
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    fn touch_again(&mut self, again: &IndexTouched<T, K>) {
        if let Some(touched) = &mut self.touched {
            touched.extend(again);
        }
    }

    /// As [`KeyLog`]'s: every instant and member the operation wrote is
    /// touched again.
    fn retouch(&mut self) {
        let (Some(prior), Some(touched)) = (&self.prior, &mut self.touched) else {
            return;
        };
        touched.keys.extend(prior.keys.keys().cloned());
        for (at, id) in prior.members.keys() {
            touched.keys.insert(at.clone());
            touched.members.insert((at.clone(), id.clone()));
        }
    }

    fn touch_key(&mut self, at: &T) {
        if let Some(touched) = &mut self.touched
            && !touched.keys.contains(at)
        {
            touched.keys.insert(at.clone());
        }
    }

    fn touch_member(&mut self, at: &T, id: &K) {
        if let Some(touched) = &mut self.touched {
            touched.members.insert((at.clone(), id.clone()));
        }
    }

    /// `index.entry(at).or_default().insert(id)`, logged.
    pub(crate) fn insert(&mut self, index: &mut BTreeMap<T, BTreeSet<K>>, at: T, id: K) -> bool {
        self.touch_key(&at);
        self.touch_member(&at, &id);
        if let Some(prior) = &mut self.prior {
            trip();
            prior
                .keys
                .entry(at.clone())
                .or_insert_with(|| index.contains_key(&at));
            prior
                .members
                .entry((at.clone(), id.clone()))
                .or_insert_with(|| index.get(&at).is_some_and(|ids| ids.contains(&id)));
        }
        index.entry(at).or_default().insert(id)
    }

    /// Removes `id` from the set at `at`, when there is one, logged. An
    /// emptied set stays a key, as with `get_mut(..).remove(..)`.
    pub(crate) fn remove(&mut self, index: &mut BTreeMap<T, BTreeSet<K>>, at: &T, id: &K) -> bool {
        if !index.contains_key(at) {
            return false;
        }
        self.touch_member(at, id);
        let Some(ids) = index.get_mut(at) else {
            return false;
        };
        if let Some(prior) = &mut self.prior {
            trip();
            prior
                .members
                .entry((at.clone(), id.clone()))
                .or_insert_with(|| ids.contains(id));
        }
        ids.remove(id)
    }

    /// `index.remove(at)`, logged with every member it held.
    pub(crate) fn remove_key(
        &mut self,
        index: &mut BTreeMap<T, BTreeSet<K>>,
        at: &T,
    ) -> Option<BTreeSet<K>> {
        let ids = index.get(at)?;
        if let Some(touched) = &mut self.touched {
            touched.keys.insert(at.clone());
            for id in ids {
                touched.members.insert((at.clone(), id.clone()));
            }
        }
        if let Some(prior) = &mut self.prior {
            trip();
            prior.keys.entry(at.clone()).or_insert(true);
            for id in ids {
                prior
                    .members
                    .entry((at.clone(), id.clone()))
                    .or_insert(true);
            }
        }
        index.remove(at)
    }

    /// `index.retain(|_, ids| !ids.is_empty())`, logging each instant it
    /// removes.
    pub(crate) fn retain_nonempty(&mut self, index: &mut BTreeMap<T, BTreeSet<K>>) {
        if let Some(touched) = &mut self.touched {
            for (at, _) in index.iter().filter(|(_, ids)| ids.is_empty()) {
                touched.keys.insert(at.clone());
            }
        }
        if let Some(prior) = &mut self.prior {
            for (at, _) in index.iter().filter(|(_, ids)| ids.is_empty()) {
                trip();
                prior.keys.entry(at.clone()).or_insert(true);
            }
        }
        index.retain(|_, ids| !ids.is_empty());
    }

    fn apply(&self, index: &mut BTreeMap<T, BTreeSet<K>>) {
        let Some(prior) = &self.prior else {
            return;
        };
        for ((at, id), held) in &prior.members {
            if *held {
                index.entry(at.clone()).or_default().insert(id.clone());
            } else if let Some(ids) = index.get_mut(at) {
                ids.remove(id);
            }
        }
        for (at, present) in &prior.keys {
            if *present {
                index.entry(at.clone()).or_default();
            } else {
                index.remove(at);
            }
        }
    }

    #[cfg(any(debug_assertions, test))]
    fn logged(&self) -> usize {
        self.prior
            .as_ref()
            .map_or(0, |prior| prior.keys.len() + prior.members.len())
    }
}

/// Every persisted field of the root that the key-level log does not cover,
/// as it was when the operation started: small, or growing with leases,
/// holders and the hot terminal records attached, never with the open
/// demands or the passes. Each operation already pays a term of the same
/// order (`refresh_continuation` reads the lease and participant books and
/// the observation heads; every applied operation marks every report grant
/// dirty), so copying them on entry adds no term that grows with the root.
#[derive(Clone)]
pub(crate) struct FieldsAtEntry {
    pub(crate) format_version: u32,
    pub(crate) state_revision: crate::ResourceRevision,
    pub(crate) continuation: canwu_api::PayloadRequiredEvidenceContinuationV1,
    pub(crate) identity_evidence: canwu_api::IdentityEvidenceDependenciesV1,
    pub(crate) limits: crate::ResourceLimitsV1,
    pub(crate) definitions:
        BTreeMap<crate::ResourceDefinitionRevisionId, crate::ResourceDefinitionRevision>,
    pub(crate) units: BTreeMap<crate::ResourceUnitRevisionId, crate::ResourceUnitRevision>,
    pub(crate) protected_floor_policies:
        BTreeMap<crate::ProtectedFloorPolicyRevisionId, crate::ProtectedFloorPolicyRevision>,
    pub(crate) report_grants: BTreeMap<crate::ResourceReportGrantId, crate::ResourceReportGrantV1>,
    pub(crate) observation_heads:
        BTreeMap<crate::ResourceObservationHeadId, crate::ResourceObservationHeadV1>,
    pub(crate) observation_head_by_grant:
        BTreeMap<crate::ResourceReportGrantId, crate::ResourceObservationHeadId>,
    pub(crate) report_dirty_grants: BTreeSet<crate::ResourceReportGrantId>,
    pub(crate) report_due_index: BTreeMap<i64, BTreeSet<crate::ResourceReportGrantId>>,
    pub(crate) report_cursor: Option<crate::ResourceReportGrantId>,
    pub(crate) run_budget: crate::RunBudgetRevisionV1,
    pub(crate) completion_leases: crate::CompletionLeaseBookV1,
    pub(crate) external_completion_participants: crate::ExternalCompletionParticipantBookV1,
    pub(crate) completion_report_reservations:
        BTreeMap<crate::CompletionLeaseAcquisitionId, BTreeSet<crate::ResourceReportGrantId>>,
    pub(crate) completion_report_ready:
        BTreeMap<crate::CompletionLeaseAcquisitionId, crate::ResourceRevision>,
    pub(crate) archive_head: crate::ResourceArchiveHeadStateV1,
    pub(crate) archive_retention_handles: BTreeMap<String, crate::ResourceArchiveRetentionHandleV1>,
    pub(crate) archive_maintenance_receipts:
        BTreeMap<u64, crate::ResourceArchiveMaintenanceReceiptV1>,
    pub(crate) conservation: crate::ConservationTotalsV1,
    pub(crate) next_admitted_sequence: u64,
    pub(crate) hot_terminal: crate::ResourceHotTerminalLedgerV1,
    pub(crate) live: crate::ResourceLiveLedgerV1,
    pub(crate) archive_horizon: Option<crate::ResourceArchiveHorizonStateV1>,
}

impl FieldsAtEntry {
    /// The fields of `state`. Destructured field by field, so a field added
    /// to [`ResourceState`] does not compile here until it is placed in a
    /// tier.
    pub(crate) fn of(state: &ResourceState) -> Self {
        let ResourceState {
            format_version,
            state_revision,
            continuation,
            identity_evidence,
            limits,
            definitions,
            units,
            protected_floor_policies,
            // Key-level log.
            accounts: _,
            demands: _,
            reservations: _,
            allocation_legs: _,
            transfers: _,
            consumptions: _,
            losses: _,
            fulfillments: _,
            outcomes: _,
            report_grants,
            // Key-level log.
            access_grants: _,
            observation_heads,
            observation_head_by_grant,
            report_dirty_grants,
            report_due_index,
            report_cursor,
            run_budget,
            completion_leases,
            external_completion_participants,
            completion_report_reservations,
            completion_report_ready,
            // Key-level log.
            demand_due_index: _,
            demand_expiry_index: _,
            reservation_by_demand: _,
            dirty_demands: _,
            active_transfers: _,
            terminal_archive_candidates: _,
            terminal_archive_waiting: _,
            archive_head,
            archive_retention_handles,
            archive_maintenance_receipts,
            conservation,
            next_admitted_sequence,
            hot_terminal,
            live,
            // Key-level log.
            custodian_accounts: _,
            // Shared by every copy of the root on purpose; never restored.
            partition_probes: _,
            // The requester index is restored key by key; the checks do not
            // change inside an operation.
            settling: _,
            undo: _,
            archive_horizon,
        } = state;
        Self {
            format_version: *format_version,
            state_revision: *state_revision,
            continuation: continuation.clone(),
            identity_evidence: identity_evidence.clone(),
            limits: *limits,
            definitions: definitions.clone(),
            units: units.clone(),
            protected_floor_policies: protected_floor_policies.clone(),
            report_grants: report_grants.clone(),
            observation_heads: observation_heads.clone(),
            observation_head_by_grant: observation_head_by_grant.clone(),
            report_dirty_grants: report_dirty_grants.clone(),
            report_due_index: report_due_index.clone(),
            report_cursor: report_cursor.clone(),
            run_budget: run_budget.clone(),
            completion_leases: completion_leases.clone(),
            external_completion_participants: external_completion_participants.clone(),
            completion_report_reservations: completion_report_reservations.clone(),
            completion_report_ready: completion_report_ready.clone(),
            archive_head: archive_head.clone(),
            archive_retention_handles: archive_retention_handles.clone(),
            archive_maintenance_receipts: archive_maintenance_receipts.clone(),
            conservation: *conservation,
            next_admitted_sequence: *next_admitted_sequence,
            hot_terminal: hot_terminal.clone(),
            live: live.clone(),
            archive_horizon: archive_horizon.clone(),
        }
    }

    /// Puts every field back on `state`.
    fn apply(&self, state: &mut ResourceState) {
        let Self {
            format_version,
            state_revision,
            continuation,
            identity_evidence,
            limits,
            definitions,
            units,
            protected_floor_policies,
            report_grants,
            observation_heads,
            observation_head_by_grant,
            report_dirty_grants,
            report_due_index,
            report_cursor,
            run_budget,
            completion_leases,
            external_completion_participants,
            completion_report_reservations,
            completion_report_ready,
            archive_head,
            archive_retention_handles,
            archive_maintenance_receipts,
            conservation,
            next_admitted_sequence,
            hot_terminal,
            live,
            archive_horizon,
        } = self;
        state.format_version = *format_version;
        state.state_revision = *state_revision;
        state.continuation.clone_from(continuation);
        state.identity_evidence.clone_from(identity_evidence);
        state.limits = *limits;
        state.definitions.clone_from(definitions);
        state.units.clone_from(units);
        state
            .protected_floor_policies
            .clone_from(protected_floor_policies);
        state.report_grants.clone_from(report_grants);
        state.observation_heads.clone_from(observation_heads);
        state
            .observation_head_by_grant
            .clone_from(observation_head_by_grant);
        state.report_dirty_grants.clone_from(report_dirty_grants);
        state.report_due_index.clone_from(report_due_index);
        state.report_cursor.clone_from(report_cursor);
        state.run_budget.clone_from(run_budget);
        state.completion_leases.clone_from(completion_leases);
        state
            .external_completion_participants
            .clone_from(external_completion_participants);
        state
            .completion_report_reservations
            .clone_from(completion_report_reservations);
        state
            .completion_report_ready
            .clone_from(completion_report_ready);
        state.archive_head.clone_from(archive_head);
        state
            .archive_retention_handles
            .clone_from(archive_retention_handles);
        state
            .archive_maintenance_receipts
            .clone_from(archive_maintenance_receipts);
        state.conservation = *conservation;
        state.next_admitted_sequence = *next_admitted_sequence;
        state.hot_terminal.clone_from(hot_terminal);
        state.live.clone_from(live);
        state.archive_horizon.clone_from(archive_horizon);
    }
}

/// The undo log of the operation a root is settling (see the module
/// documentation). It sits beside the root's records like
/// [`crate::settle::BoundarySettling`]: never persisted, equal to any other,
/// and empty and inactive in every clone.
#[derive(Default)]
pub(crate) struct OperationUndo {
    pub(crate) accounts: KeyLog<ResourceAccountId, ResourceAccount>,
    pub(crate) demands: KeyLog<ResourceDemandId, ResourceDemand>,
    pub(crate) reservations: KeyLog<ResourceReservationId, ResourceReservation>,
    pub(crate) allocation_legs: KeyLog<ResourceAllocationLegId, ResourceAllocationLeg>,
    pub(crate) transfers: KeyLog<ResourceTransferId, ResourceTransfer>,
    pub(crate) consumptions: KeyLog<ResourceConsumptionId, ResourceConsumption>,
    pub(crate) losses: KeyLog<ResourceLossId, ResourceLoss>,
    pub(crate) fulfillments: KeyLog<ResourceFulfillmentId, ResourceFulfillment>,
    pub(crate) outcomes: KeyLog<ResourceOperationKey, ResourceOperationOutcome>,
    pub(crate) access_grants: KeyLog<ResourceAccessGrantId, ResourceAccessGrantRecordV1>,
    pub(crate) custodian_accounts: KeyLog<KnowledgeHolderRef, BTreeSet<ResourceAccountId>>,
    pub(crate) reservation_by_demand: KeyLog<ResourceDemandId, BTreeSet<ResourceReservationId>>,
    pub(crate) terminal_archive_candidates: KeyLog<u64, ResourceTerminalRecordKeyV1>,
    pub(crate) terminal_archive_waiting: KeyLog<u64, ResourceTerminalRecordKeyV1>,
    pub(crate) demand_due_index: IndexLog<SimTime, ResourceDemandId>,
    pub(crate) demand_expiry_index: IndexLog<SimTime, ResourceDemandId>,
    pub(crate) dirty_demands: SetLog<ResourceDemandId>,
    pub(crate) active_transfers: SetLog<ResourceTransferId>,
    fields: Option<Box<FieldsAtEntry>>,
    /// The requesters the boundary's index forgot, as at the operation's
    /// start (test builds only; see [`crate::settle::BoundarySettling`]).
    #[cfg(test)]
    forgotten: Option<BTreeSet<KnowledgeHolderRef>>,
    /// The running count of the root's persisted bytes (stage 2), kept
    /// while the plugin's fast path settles a boundary on the root, with
    /// the keys each log noted since it last counted them.
    pub(crate) running: Option<Box<RunningBytes>>,
    /// The requesters whose count of hot terminal demands in the ledger
    /// changed since the running count last counted them, while it is kept.
    hot_requesters: Option<BTreeSet<KnowledgeHolderRef>>,
    /// The requesters the logged operation noted, which a take-back on the
    /// log notes again (the ledger is a whole field the take-back restores).
    hot_requesters_logged: BTreeSet<KnowledgeHolderRef>,
    /// Whole-root copies of this root held to be put back
    /// ([`ResourceState::restore_whole`], the output batch's candidate): a
    /// count between a copy and its return took keys the return writes
    /// again, so while one is held the keys each count takes are kept, and
    /// noted again when a copy comes back (G-145).
    copies_held: u32,
    taken_since_copy: Option<Box<Touched>>,
    /// Whether the running count was counted from the whole root while a
    /// copy was held: a copy that comes back then drops it.
    whole_count_since_copy: bool,
    /// The tally of the active reservations by account (G-145), kept while
    /// the plugin's fast path settles a boundary on the root, from its
    /// first allocation; the reservations' log marks the keys written since
    /// it last read them.
    pub(crate) tally: Option<Box<ReservedTally>>,
    /// How the tally differed from a read of every reservation when it was
    /// dropped in the middle of the boundary, if it did: the end of the
    /// boundary reports it as its own compare would (review r1, N1).
    pub(crate) dropped_tally_mismatch: Option<String>,
    /// How the running count differed from the split copy's when it was
    /// dropped in the middle of the boundary, if it did (N1).
    pub(crate) dropped_count_mismatch: Option<String>,
    /// Whether the end of the boundary compared the count and the tally
    /// already, and handed their differences over
    /// ([`ResourceState::compare_at_boundary_end`]): the fallback then has
    /// nothing left to compare (G-147).
    pub(crate) compared_at_end: bool,
}

/// How the running count, the reservation tally, and the requester index of
/// a failed fast attempt differed when the fallback dropped them with the
/// attempt's root (G-146, G-147).
#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct FallbackDifferences {
    /// The reservation tally's, which the caller counts.
    pub(crate) tally: Option<String>,
    /// The running byte count's, which the fallback's record names.
    pub(crate) count: Option<String>,
    /// The requester index's, which the caller counts (G-146).
    pub(crate) index: Option<String>,
}

/// Applies `$body` to every key-level log of an [`OperationUndo`].
macro_rules! each_key_log {
    ($undo:expr, $log:ident => $body:expr) => {{
        {
            let $log = &mut $undo.accounts;
            $body;
        }
        {
            let $log = &mut $undo.demands;
            $body;
        }
        {
            let $log = &mut $undo.reservations;
            $body;
        }
        {
            let $log = &mut $undo.allocation_legs;
            $body;
        }
        {
            let $log = &mut $undo.transfers;
            $body;
        }
        {
            let $log = &mut $undo.consumptions;
            $body;
        }
        {
            let $log = &mut $undo.losses;
            $body;
        }
        {
            let $log = &mut $undo.fulfillments;
            $body;
        }
        {
            let $log = &mut $undo.outcomes;
            $body;
        }
        {
            let $log = &mut $undo.access_grants;
            $body;
        }
        {
            let $log = &mut $undo.custodian_accounts;
            $body;
        }
        {
            let $log = &mut $undo.reservation_by_demand;
            $body;
        }
        {
            let $log = &mut $undo.terminal_archive_candidates;
            $body;
        }
        {
            let $log = &mut $undo.terminal_archive_waiting;
            $body;
        }
        {
            let $log = &mut $undo.demand_due_index;
            $body;
        }
        {
            let $log = &mut $undo.demand_expiry_index;
            $body;
        }
        {
            let $log = &mut $undo.dirty_demands;
            $body;
        }
        {
            let $log = &mut $undo.active_transfers;
            $body;
        }
    }};
}

impl OperationUndo {
    /// Whether an operation is being logged.
    pub(crate) fn is_active(&self) -> bool {
        self.fields.is_some()
    }

    /// The fields the logged operation found when it started, if one is
    /// logged.
    pub(crate) fn fields_at_start(&self) -> Option<&FieldsAtEntry> {
        self.fields.as_deref()
    }

    /// A whole other root takes this one's place under the running count,
    /// which no longer knows which whole fields it counted, and counts
    /// again every key a count took since the copy was taken: or, when the
    /// count was counted from the whole root since, is dropped, to be
    /// counted from the whole root again. The tally is dropped: the next
    /// allocation builds it again (G-145).
    pub(crate) fn whole_root_replaced(&mut self) {
        if let Some(running) = self.running.as_mut() {
            running.forget_fields();
        }
        if self.whole_count_since_copy {
            self.untrack();
        } else if let Some(since) = self.taken_since_copy.take() {
            self.touch_again(&since);
            self.taken_since_copy = Some(since);
        }
        self.drop_tally();
    }

    /// Whether [`Self::whole_root_replaced`] drops the running count: it
    /// was counted from the whole root since the copy was taken.
    pub(crate) const fn drops_count_when_replaced(&self) -> bool {
        self.running.is_some() && self.whole_count_since_copy
    }

    /// Notes that a whole-root copy of this root is held, to be put back or
    /// dropped ([`Self::release_copy`]).
    pub(crate) fn hold_copy(&mut self) {
        self.copies_held = self.copies_held.saturating_add(1);
        if self.taken_since_copy.is_none() {
            self.taken_since_copy = Some(Box::default());
        }
    }

    /// Notes that a copy [`Self::hold_copy`] noted is no longer held.
    pub(crate) fn release_copy(&mut self) {
        self.copies_held = self.copies_held.saturating_sub(1);
        if self.copies_held == 0 {
            self.taken_since_copy = None;
            self.whole_count_since_copy = false;
        }
    }

    /// Notes that the running count was counted from the whole root.
    pub(crate) fn note_whole_count(&mut self) {
        if self.copies_held > 0 {
            self.whole_count_since_copy = true;
        }
    }

    /// Drops the reservation tally and stops marking.
    pub(crate) fn drop_tally(&mut self) {
        self.tally = None;
        self.reservations.unmark();
    }

    /// Starts noting the keys every write touches, for a running byte
    /// count about to be counted from the whole root.
    pub(crate) fn track(&mut self) {
        each_key_log!(self, log => log.track());
        self.hot_requesters = Some(BTreeSet::new());
    }

    /// Drops the running byte count and stops noting touched keys: the
    /// root is to be counted afresh, if at all.
    pub(crate) fn untrack(&mut self) {
        each_key_log!(self, log => log.untrack());
        self.hot_requesters = None;
        self.running = None;
    }

    /// Notes that the ledger's count of hot terminal demands of `requester`
    /// changed: touched while a running byte count is kept, and logged
    /// while an operation is, with a count or without one, as
    /// [`KeyLog`] logs a key's prior value. A count first built inside the
    /// operation (its limit check's) has read the requester, and a
    /// take-back on the log must note it again (review r1, S1).
    pub(crate) fn note_hot_requester(&mut self, requester: &KnowledgeHolderRef) {
        if let Some(touched) = &mut self.hot_requesters
            && !touched.contains(requester)
        {
            touched.insert(requester.clone());
        }
        if self.is_active() && !self.hot_requesters_logged.contains(requester) {
            self.hot_requesters_logged.insert(requester.clone());
        }
    }

    /// Before the operation is taken back on the log: everything it wrote
    /// is touched (and the reservations marked) again, for a count or a
    /// tally that read it since.
    fn retouch(&mut self) {
        each_key_log!(self, log => log.retouch());
        if let Some(touched) = &mut self.hot_requesters {
            touched.extend(self.hot_requesters_logged.iter().cloned());
        }
    }

    /// Notes `again` as touched, while the running count is kept.
    fn touch_again(&mut self, again: &Touched) {
        let Touched {
            accounts,
            demands,
            reservations,
            allocation_legs,
            transfers,
            consumptions,
            losses,
            fulfillments,
            outcomes,
            access_grants,
            custodian_accounts,
            reservation_by_demand,
            terminal_archive_candidates,
            terminal_archive_waiting,
            demand_due_index,
            demand_expiry_index,
            dirty_demands,
            active_transfers,
            hot_requesters,
        } = again;
        self.accounts.touch_again(accounts);
        self.demands.touch_again(demands);
        self.reservations.touch_again(reservations);
        self.allocation_legs.touch_again(allocation_legs);
        self.transfers.touch_again(transfers);
        self.consumptions.touch_again(consumptions);
        self.losses.touch_again(losses);
        self.fulfillments.touch_again(fulfillments);
        self.outcomes.touch_again(outcomes);
        self.access_grants.touch_again(access_grants);
        self.custodian_accounts.touch_again(custodian_accounts);
        self.reservation_by_demand
            .touch_again(reservation_by_demand);
        self.terminal_archive_candidates
            .touch_again(terminal_archive_candidates);
        self.terminal_archive_waiting
            .touch_again(terminal_archive_waiting);
        self.demand_due_index.touch_again(demand_due_index);
        self.demand_expiry_index.touch_again(demand_expiry_index);
        self.dirty_demands.touch_again(dirty_demands);
        self.active_transfers.touch_again(active_transfers);
        if let Some(touched) = &mut self.hot_requesters {
            touched.extend(hot_requesters.iter().cloned());
        }
    }

    /// The keys written since the running count last counted them; the
    /// noting goes on.
    pub(crate) fn take_touched(&mut self) -> Touched {
        let taken = Touched {
            accounts: self.accounts.take_touched(),
            demands: self.demands.take_touched(),
            reservations: self.reservations.take_touched(),
            allocation_legs: self.allocation_legs.take_touched(),
            transfers: self.transfers.take_touched(),
            consumptions: self.consumptions.take_touched(),
            losses: self.losses.take_touched(),
            fulfillments: self.fulfillments.take_touched(),
            outcomes: self.outcomes.take_touched(),
            access_grants: self.access_grants.take_touched(),
            custodian_accounts: self.custodian_accounts.take_touched(),
            reservation_by_demand: self.reservation_by_demand.take_touched(),
            terminal_archive_candidates: self.terminal_archive_candidates.take_touched(),
            terminal_archive_waiting: self.terminal_archive_waiting.take_touched(),
            demand_due_index: self.demand_due_index.take_touched(),
            demand_expiry_index: self.demand_expiry_index.take_touched(),
            dirty_demands: self.dirty_demands.take_touched(),
            active_transfers: self.active_transfers.take_touched(),
            hot_requesters: self
                .hot_requesters
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default(),
        };
        // While a whole-root copy is held, what the count takes is kept, to
        // be counted again if the copy comes back.
        if let Some(since) = &mut self.taken_since_copy {
            since.extend(&taken);
        }
        taken
    }

    fn end(&mut self) {
        each_key_log!(self, log => log.end());
        self.hot_requesters_logged.clear();
        let fields = self.fields.take();
        // The copy becomes what the running count compares the next time
        // (G-144, item 1).
        if let (Some(running), Some(fields)) = (self.running.as_mut(), fields) {
            running.after_operation(fields);
        }
        #[cfg(test)]
        {
            self.forgotten = None;
        }
    }

    /// Drops the key-level entries, keeping the log active and the fields
    /// copied on entry: after a take-back the root is as it was when the
    /// operation started, so later writes note their prior values afresh.
    fn clear_entries(&mut self) {
        each_key_log!(self, log => log.clear());
        self.hot_requesters_logged.clear();
    }

    /// Restores every logged key and every field of `state` to its value
    /// when the operation started, the requester index with the demands.
    fn apply(&self, state: &mut ResourceState) {
        let ResourceState {
            accounts,
            demands,
            reservations,
            allocation_legs,
            transfers,
            consumptions,
            losses,
            fulfillments,
            outcomes,
            access_grants,
            custodian_accounts,
            reservation_by_demand,
            terminal_archive_candidates,
            terminal_archive_waiting,
            demand_due_index,
            demand_expiry_index,
            dirty_demands,
            active_transfers,
            settling,
            ..
        } = state;
        self.accounts.apply(accounts);
        self.demands.apply_with(demands, |id, current, prior| {
            settling.restore_demand(
                id,
                current.map(|demand| &demand.requester),
                prior.map(|demand| &demand.requester),
            );
        });
        self.reservations.apply(reservations);
        self.allocation_legs.apply(allocation_legs);
        self.transfers.apply(transfers);
        self.consumptions.apply(consumptions);
        self.losses.apply(losses);
        self.fulfillments.apply(fulfillments);
        self.outcomes.apply(outcomes);
        self.access_grants.apply(access_grants);
        self.custodian_accounts.apply(custodian_accounts);
        self.reservation_by_demand.apply(reservation_by_demand);
        self.terminal_archive_candidates
            .apply(terminal_archive_candidates);
        self.terminal_archive_waiting
            .apply(terminal_archive_waiting);
        self.demand_due_index.apply(demand_due_index);
        self.demand_expiry_index.apply(demand_expiry_index);
        self.dirty_demands.apply(dirty_demands);
        self.active_transfers.apply(active_transfers);
        #[cfg(test)]
        if let Some(forgotten) = &self.forgotten {
            settling.forgotten.clone_from(forgotten);
        }
        if let Some(fields) = &self.fields {
            fields.apply(state);
        }
    }

    /// Keys and members the log holds, over every key-level log.
    #[cfg(any(debug_assertions, test))]
    fn logged(&self) -> usize {
        self.accounts.logged()
            + self.demands.logged()
            + self.reservations.logged()
            + self.allocation_legs.logged()
            + self.transfers.logged()
            + self.consumptions.logged()
            + self.losses.logged()
            + self.fulfillments.logged()
            + self.outcomes.logged()
            + self.access_grants.logged()
            + self.custodian_accounts.logged()
            + self.reservation_by_demand.logged()
            + self.terminal_archive_candidates.logged()
            + self.terminal_archive_waiting.logged()
            + self.demand_due_index.logged()
            + self.demand_expiry_index.logged()
            + self.dirty_demands.logged()
            + self.active_transfers.logged()
    }
}

impl Clone for OperationUndo {
    /// A clone of a root starts with no log: the log belongs to the
    /// operation the original is settling.
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for OperationUndo {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for OperationUndo {}

impl std::fmt::Debug for OperationUndo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OperationUndo")
            .field("active", &self.is_active())
            .field("running", &self.running.is_some())
            .field("tally", &self.tally.is_some())
            .finish_non_exhaustive()
    }
}

/// How an operation is taken back when it does not settle.
pub(crate) enum Rollback {
    /// The undo log of the root (the fast path).
    Log,
    /// A copy of the whole root as it was (every other path).
    Copy(Box<ResourceState>),
}

/// The three routes that take an operation back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Route {
    /// The operation was refused: its writes go, its rejection is recorded.
    Apply,
    /// The result left no room for its records.
    Room,
    /// The result passed a limit of the root (`NoRoom(RootLimit)`).
    Limit,
}

impl ResourceState {
    /// Starts logging one operation.
    pub(crate) fn begin_operation_log(&mut self) {
        debug_assert!(
            !self.undo.is_active(),
            "G-144: an operation is never settled inside another"
        );
        // With a running byte count kept, the copy reuses the values the
        // count last counted (G-144, item 1).
        let fields = match self.undo.running.take() {
            Some(mut running) => {
                let fields = running.fields_at_start(self);
                self.undo.running = Some(running);
                fields
            }
            None => FieldsAtEntry::of(self),
        };
        let undo = &mut self.undo;
        each_key_log!(undo, log => log.begin());
        undo.fields = Some(Box::new(fields));
        #[cfg(test)]
        {
            undo.forgotten = Some(self.settling.forgotten.clone());
        }
    }

    /// Stops logging: the operation settled, or failed the boundary.
    pub(crate) fn end_operation_log(&mut self) {
        self.undo.end();
    }

    /// Takes the logged operation back: the root is as it was when the
    /// operation started. The log stays active and empty of keys, for the
    /// writes that follow a rejection's take-back.
    pub(crate) fn rollback_operation_log(&mut self) {
        let mut undo = std::mem::take(&mut self.undo);
        // A count or a tally that read the operation's writes reads their
        // take-back as well (G-145: before, a count inside the operation, as
        // its limit check takes, missed the take-back that followed).
        undo.retouch();
        undo.apply(self);
        self.undo = undo;
        self.undo.clear_entries();
    }

    /// Takes the operation back by `rollback` on `route`.
    pub(crate) fn take_back_operation(&mut self, rollback: Rollback, route: Route) {
        match rollback {
            Rollback::Log => {
                self.rollback_operation_log();
                #[cfg(test)]
                crate::settle::switch::count(|counts| match route {
                    Route::Apply => counts.log_rollbacks_apply += 1,
                    Route::Room => counts.log_rollbacks_room += 1,
                    Route::Limit => counts.log_rollbacks_limit += 1,
                });
            }
            Rollback::Copy(before) => {
                // The running byte count stays with the root, with the keys
                // the operation touched, which it counts again.
                self.restore_whole(*before);
                #[cfg(test)]
                crate::settle::switch::count(|counts| counts.copy_rollbacks += 1);
            }
        }
        let _ = route;
    }

    /// Puts `before`, a copy of this root taken outside any operation, back
    /// in its place, keeping the running byte count and the keys touched
    /// since the copy, which it counts again.
    pub(crate) fn restore_whole(&mut self, before: Self) {
        debug_assert!(
            !self.undo.is_active(),
            "G-144: a whole root is restored outside an operation"
        );
        self.compare_before_drop();
        let undo = std::mem::take(&mut self.undo);
        *self = before;
        self.undo = undo;
        self.undo.whole_root_replaced();
    }

    /// Before a whole other root takes this one's place: the tally, which
    /// the replacement drops, is compared with a read of every reservation
    /// of this root, and the running count, when the replacement drops it,
    /// with this root's split copy, while the root they read is at hand. A
    /// difference is kept for the end of the boundary, which reports it as
    /// its own compares would (review r1, N1). The first difference of the
    /// boundary is kept. One side failing where the other reads is a
    /// difference; both failing is not (review r2, nit 1): a failed sync or
    /// count keeps its own difference only where the read or the copy
    /// succeeds.
    pub(crate) fn compare_before_drop(&mut self) {
        if self.undo.tally.is_some()
            && self.undo.dropped_tally_mismatch.is_none()
            && let Ok(Some(difference)) = self.reserved_tally_difference()
        {
            self.undo.dropped_tally_mismatch = Some(format!("{difference}, before it was dropped"));
        }
        if self.undo.drops_count_when_replaced()
            && self.undo.dropped_count_mismatch.is_none()
            && let Ok(running) = self.running_root_bytes()
        {
            let difference = match self.encoded_root_bytes_by_copy() {
                Ok(reference) if reference == running => None,
                Ok(reference) => Some(format!(
                    "G-144: the running byte count ({running}) differs from the encoded root's ({reference})"
                )),
                Err(error) => Some(format!(
                    "G-144: the running byte count ({running}) counts where the encoded root fails ({error})"
                )),
            };
            self.undo.dropped_count_mismatch =
                difference.map(|difference| format!("{difference}, before it was dropped"));
        }
    }

    /// Before the fallback settles the boundary again (G-147): the failed
    /// fast attempt's root is dropped whole, and its tally, its running
    /// count, and its requester index (G-146) with it, so all are compared
    /// while the root they read is at hand, whatever ended the attempt. The
    /// index is compared unless the boundary compared it already. Of the
    /// other two, the difference an earlier drop of the boundary kept
    /// ([`Self::compare_before_drop`]) comes first, and nothing is returned
    /// when the end of the boundary compared both already and handed their
    /// differences over. So each is reported once.
    ///
    /// An operation that failed may have left the root half written. The
    /// tally is compared with a read of the same reservations either way.
    /// The running count is compared with the split copy's when both count;
    /// one that fails where the copy counts is a difference
    /// ([`Self::running_root_bytes`]), and nothing is reported when the copy
    /// does not count, since a half-written root need not encode. A demand
    /// enters and leaves the root and the index together, so the index of a
    /// half-written root is compared as any other.
    pub(crate) fn compare_before_fallback(&mut self) -> FallbackDifferences {
        let index = self.compare_requester_index();
        if self.undo.compared_at_end {
            return FallbackDifferences {
                index,
                ..FallbackDifferences::default()
            };
        }
        if self.undo.dropped_tally_mismatch.is_none()
            && let Ok(Some(difference)) = self.reserved_tally_difference()
        {
            self.undo.dropped_tally_mismatch =
                Some(format!("{difference}, when the fast attempt failed"));
        }
        if self.undo.dropped_count_mismatch.is_none()
            && self.undo.running.is_some()
            && let Ok(running) = self.running_root_bytes()
            && let Ok(reference) = self.encoded_root_bytes_by_copy()
        {
            // A unit test may shift the count by a byte, as at the end of
            // the boundary.
            #[cfg(test)]
            let running = running + usize::from(crate::settle::switch::running_bytes_shifted());
            if running != reference {
                self.undo.dropped_count_mismatch = Some(format!(
                    "G-144: the running byte count ({running}) differs from the encoded root's ({reference}), when the fast attempt failed"
                ));
            }
        }
        FallbackDifferences {
            tally: self.undo.dropped_tally_mismatch.take(),
            count: self.undo.dropped_count_mismatch.take(),
            index,
        }
    }

    /// The end-point rollback, on a copy (debug builds): the log of the
    /// operation that just settled, applied to a copy of its result, must
    /// give back the root as it was when the operation started (`start`).
    /// A write the log missed, wherever it was made, fails here.
    #[cfg(any(debug_assertions, test))]
    pub(crate) fn assert_log_covers(&self, start: &Self) {
        let mut restored = self.clone();
        self.undo.apply(&mut restored);
        assert!(
            restored == *start && restored.settling.requesters == start.settling.requesters,
            "G-144: the operation's undo log does not take it back ({} keys logged): {}",
            self.undo.logged(),
            first_difference(&restored, start)
        );
    }
}

/// Requires that `restored`, a root an operation was taken back on, is the
/// root `start` it began from (debug builds): by canonical bytes, by
/// equality, and by its requester index.
#[cfg(any(debug_assertions, test))]
pub(crate) fn assert_restored(restored: &ResourceState, start: &ResourceState, route: Route) {
    let bytes = |state: &ResourceState| serde_json::to_vec(state).expect("a resource root encodes");
    assert!(
        restored == start && bytes(restored) == bytes(start),
        "G-144: the {route:?} take-back did not restore the root: {}",
        first_difference(restored, start)
    );
    assert_eq!(
        restored.settling.requesters, start.settling.requesters,
        "G-144: the {route:?} take-back did not restore the requester index"
    );
    #[cfg(test)]
    assert_eq!(
        restored.settling.forgotten, start.settling.forgotten,
        "G-144: the {route:?} take-back did not restore the forgotten requesters"
    );
}

/// The persisted fields of two roots that differ, by name, for a failure
/// message.
#[cfg(any(debug_assertions, test))]
fn first_difference(left: &ResourceState, right: &ResourceState) -> String {
    let fields = |state: &ResourceState| match serde_json::to_value(state) {
        Ok(serde_json::Value::Object(fields)) => fields,
        _ => serde_json::Map::new(),
    };
    let (left, right) = (fields(left), fields(right));
    let differing: Vec<_> = left
        .keys()
        .chain(right.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|field| left.get(*field) != right.get(*field))
        .map(|field| {
            let detail = |fields: &serde_json::Map<String, serde_json::Value>| {
                let text = fields
                    .get(field)
                    .map_or_else(|| "absent".to_owned(), ToString::to_string);
                text.chars().take(600).collect::<String>()
            };
            format!("`{field}`: {} vs {}", detail(&left), detail(&right))
        })
        .collect();
    if differing.is_empty() {
        "no persisted field differs (the requester index does)".to_owned()
    } else {
        differing.join("; ")
    }
}

/// A test build's write trip, for the fault sweep ([`sweep`]); nothing in
/// any other build.
#[cfg(not(test))]
#[inline]
fn trip() {}

#[cfg(test)]
fn trip() {
    sweep::trip();
}

/// The fault sweep (test builds only). With it on, every operation the fast
/// path settles is first settled on copies of its root that are taken back
/// at each point it can be: after its k-th logged write for k = 0, 1, … until
/// it settles with fewer writes, by a forced room shortage, and by a forced
/// `NoRoom(RootLimit)` at its very end. Each copy must then be the root the
/// operation started from ([`assert_restored`]): the end-point take-back is
/// the one that catches a write that was never logged.
#[cfg(test)]
pub(crate) mod sweep {
    use super::Route;
    use std::cell::Cell;

    /// The payload of a tripped write.
    pub(crate) struct Trip;

    thread_local! {
        static ENABLED: Cell<bool> = const { Cell::new(false) };
        static SWEEPING: Cell<bool> = const { Cell::new(false) };
        static TRIP_AFTER: Cell<Option<u64>> = const { Cell::new(None) };
        static WRITES: Cell<u64> = const { Cell::new(0) };
        static FORCED: Cell<Option<Route>> = const { Cell::new(None) };
        static TRIPS: Cell<u64> = const { Cell::new(0) };
        static FORCED_ROOM: Cell<u64> = const { Cell::new(0) };
        static FORCED_LIMIT: Cell<u64> = const { Cell::new(0) };
    }

    /// Trips the armed write: unwinds, without the panic hook, before the
    /// write after the armed count.
    pub(crate) fn trip() {
        if let Some(after) = TRIP_AFTER.with(Cell::get) {
            let written = WRITES.with(Cell::get);
            if written >= after {
                TRIP_AFTER.with(|cell| cell.set(None));
                std::panic::resume_unwind(Box::new(Trip));
            }
            WRITES.with(|cell| cell.set(written + 1));
        }
    }

    /// Runs `run` with the sweep on.
    pub(crate) fn with_sweep<T>(run: impl FnOnce() -> T) -> T {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                ENABLED.with(|cell| cell.set(self.0));
            }
        }
        let _reset = Reset(ENABLED.with(|cell| cell.replace(true)));
        run()
    }

    /// Whether operations are swept: on, and not inside a sweep's own copy.
    pub(crate) fn active() -> bool {
        ENABLED.with(Cell::get) && !SWEEPING.with(Cell::get)
    }

    /// Whether a sweep's copy is being settled: the test counts stop.
    pub(crate) fn sweeping() -> bool {
        SWEEPING.with(Cell::get)
    }

    /// Runs `run` as a sweep's copy.
    pub(crate) fn as_copy<T>(run: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                SWEEPING.with(|cell| cell.set(false));
                TRIP_AFTER.with(|cell| cell.set(None));
                FORCED.with(|cell| cell.set(None));
            }
        }
        SWEEPING.with(|cell| cell.set(true));
        let _reset = Reset;
        run()
    }

    /// Arms a trip before the write after `after` logged writes.
    pub(crate) fn arm_trip(after: u64) {
        WRITES.with(|cell| cell.set(0));
        TRIP_AFTER.with(|cell| cell.set(Some(after)));
    }

    /// Forces the take-back on `route` in the copy being settled.
    pub(crate) fn force(route: Route) {
        FORCED.with(|cell| cell.set(Some(route)));
    }

    /// Whether the take-back on `route` is forced.
    pub(crate) fn forced(route: Route) -> bool {
        FORCED.with(|cell| cell.get() == Some(route))
    }

    /// Counts one tripped write taken back.
    pub(crate) fn note_trip() {
        TRIPS.with(|cell| cell.set(cell.get() + 1));
    }

    /// Counts one take-back on the log that restored the root on `route`,
    /// when that route was the one forced: a rejection taken back in a
    /// forced copy is not counted.
    pub(crate) fn note_forced_take_back(route: Route) {
        if !forced(route) {
            return;
        }
        match route {
            Route::Room => FORCED_ROOM.with(|cell| cell.set(cell.get() + 1)),
            Route::Limit => FORCED_LIMIT.with(|cell| cell.set(cell.get() + 1)),
            Route::Apply => {}
        }
    }

    /// What this thread's sweeps checked so far.
    #[derive(Clone, Copy, Debug, Default)]
    pub(crate) struct Checked {
        /// Tripped writes taken back.
        pub(crate) trips: u64,
        /// Forced room shortages taken back on the log.
        pub(crate) room: u64,
        /// Forced `NoRoom(RootLimit)` take-backs on the log.
        pub(crate) limit: u64,
    }

    /// The take-backs this thread's sweeps checked so far.
    pub(crate) fn checked() -> Checked {
        Checked {
            trips: TRIPS.with(Cell::get),
            room: FORCED_ROOM.with(Cell::get),
            limit: FORCED_LIMIT.with(Cell::get),
        }
    }
}
