//! The persisted size of a resource root, counted without a copy (G-144,
//! stage 1).
//!
//! [`ResourceState::encoded_root_bytes`] is what `max_state_bytes` bounds:
//! the live root encoded, every hot terminal entry, and every live entry.
//! 0.33.0 computed it by copying the whole state and splitting the copy
//! ([`ResourceState::split_parts`]). On the plugin's fast path
//! ([`OperationChecks::Limits`]) it now writes a borrowed view of the live
//! root that split would leave through a counting writer: the same fields in
//! the same order, under the same names and rules, with the attached records
//! split moves out left out of their maps. The entries split moves out are
//! built from the attached records alone, as split builds them, and counted
//! the same way. The number is the same, and so is every error, in the same
//! order. Debug builds compute the copy-based number beside it and require
//! the two to be equal; every other path (the fallback, the whole
//! validation of other callers, and 0.32.0's path in the unit tests) keeps
//! the copy-based number (CM Design, `<CMD-1>`). The fast path's limit
//! check reads the running count instead (stage 2,
//! [`crate::running_bytes`]), which shares this module's views.

use crate::root::encoded_len;
use crate::settle::OperationChecks;
use crate::{
    ResourceCustodianAccountsV1, ResourceDemandId, ResourceError, ResourceLiveEntryV1,
    ResourceLivePayloadV1, ResourceLiveRecordKeyV1, ResourceReservationId,
    ResourceRunBudgetPartitionEntryV1, ResourceState, ResourceTerminalRecordKeyV1,
};
use serde::ser::{SerializeMap, SerializeStruct};
use serde::{Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

impl ResourceState {
    /// Bytes the root occupies persisted: its live root encoded, every hot
    /// terminal entry, and every live entry. This is what `max_state_bytes`
    /// bounds. Counted from a borrowed view on the fast path (see the module
    /// documentation), from a split copy otherwise.
    pub(crate) fn encoded_root_bytes(&self) -> Result<usize, ResourceError> {
        if self.settling.checks != OperationChecks::Limits {
            return self.encoded_root_bytes_by_copy();
        }
        let counted = self.encoded_root_bytes_counted();
        #[cfg(debug_assertions)]
        {
            let reference = self.encoded_root_bytes_by_copy();
            assert_eq!(
                counted, reference,
                "G-144: the counted root size differs from the size of the split copy"
            );
        }
        counted
    }

    /// [`Self::encoded_root_bytes`] by a borrowed view of the live root.
    pub(crate) fn encoded_root_bytes_counted(&self) -> Result<usize, ResourceError> {
        // The hot terminal entries split moves out, each counted, in order.
        let mut entries = Vec::with_capacity(self.terminal_archive_candidates.len());
        for (sequence, key) in &self.terminal_archive_candidates {
            entries.push(self.hot_terminal_entry(*sequence, key)?);
        }
        let mut hot_bytes = self.hot_terminal.bytes;
        for entry in &entries {
            hot_bytes = hot_bytes
                .checked_add(entry.encoded_len()?)
                .ok_or(ResourceError::Overflow)?;
        }
        drop(entries);
        let detached = Detached::of(self);
        // The live entries split moves out, counted on a copy of the ledger.
        let mut live = self.live.clone();
        let mut count = |entry: &ResourceLiveEntryV1| -> Result<(), ResourceError> {
            let size = encoded_len(entry)?;
            live.count(&entry.payload, size, true)
        };
        // Each epoch goes to the first partition of its key, as split takes
        // it out of the book.
        let mut taken = BTreeSet::new();
        let mut partitions = Vec::with_capacity(self.run_budget.partitions.len());
        for partition in &self.run_budget.partitions {
            let key = partition.key();
            let epoch_key = (key.authority.clone(), key.operation_namespace.clone());
            let epoch = match self.completion_leases.epochs.get(&epoch_key) {
                Some(epoch) if taken.insert(epoch_key) => Some(epoch.clone()),
                _ => None,
            };
            partitions.push(ResourceLiveEntryV1 {
                key: ResourceLiveRecordKeyV1::Partition(key),
                payload: ResourceLivePayloadV1::Partition(ResourceRunBudgetPartitionEntryV1 {
                    partition: partition.clone(),
                    epoch,
                }),
            });
        }
        if taken.len() != self.completion_leases.epochs.len() {
            return Err(ResourceError::InvalidDefinition(
                "a completion admission epoch names no run budget partition".to_owned(),
            ));
        }
        for (id, value) in &self.accounts {
            count(&ResourceLiveEntryV1 {
                key: ResourceLiveRecordKeyV1::Account(id.clone()),
                payload: ResourceLivePayloadV1::Account(value.clone()),
            })?;
        }
        for (id, value) in &self.access_grants {
            count(&ResourceLiveEntryV1 {
                key: ResourceLiveRecordKeyV1::AccessGrant(id.clone()),
                payload: ResourceLivePayloadV1::AccessGrant(value.clone()),
            })?;
        }
        for (id, value) in &self.definitions {
            count(&ResourceLiveEntryV1 {
                key: ResourceLiveRecordKeyV1::Definition(id.clone()),
                payload: ResourceLivePayloadV1::Definition(value.clone()),
            })?;
        }
        for (id, value) in &self.units {
            count(&ResourceLiveEntryV1 {
                key: ResourceLiveRecordKeyV1::Unit(id.clone()),
                payload: ResourceLivePayloadV1::Unit(value.clone()),
            })?;
        }
        for (holder, accounts) in &self.custodian_accounts {
            count(&ResourceLiveEntryV1 {
                key: ResourceLiveRecordKeyV1::Custodian(holder.clone()),
                payload: ResourceLivePayloadV1::Custodian(ResourceCustodianAccountsV1 {
                    holder: holder.clone(),
                    accounts: accounts.clone(),
                }),
            })?;
        }
        for entry in &partitions {
            count(entry)?;
        }
        let mut hot_terminal = self.hot_terminal.clone();
        hot_terminal.bytes = hot_bytes;
        let view = LiveRootView {
            state: self,
            detached: &detached,
            hot_terminal: &hot_terminal,
            live: &live,
        };
        let head = root_len(&view)?;
        usize::try_from(hot_bytes)
            .ok()
            .and_then(|bytes| bytes.checked_add(head))
            .and_then(|bytes| {
                usize::try_from(live.bytes)
                    .ok()
                    .and_then(|live| bytes.checked_add(live))
            })
            .ok_or(ResourceError::Overflow)
    }
}

/// The encoded length of the live root `view`, as `serde_json::to_vec`
/// would give it, without the bytes.
fn root_len(view: &LiveRootView<'_, '_>) -> Result<usize, ResourceError> {
    /// Counts the bytes written to it and keeps none.
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, view).map_err(|error| {
        ResourceError::InvalidDefinition(format!(
            "resource authoritative state cannot be encoded: {error}"
        ))
    })?;
    Ok(counter.0)
}

/// The attached hot terminal records split moves out of the live root, by
/// the map that holds each.
#[derive(Default)]
pub(crate) struct Detached<'a> {
    outcomes: BTreeSet<&'a crate::ResourceOperationKey>,
    demands: BTreeSet<&'a ResourceDemandId>,
    reservations: BTreeSet<&'a ResourceReservationId>,
    allocation_legs: BTreeSet<&'a crate::ResourceAllocationLegId>,
    consumptions: BTreeSet<&'a crate::ResourceConsumptionId>,
    fulfillments: BTreeSet<&'a crate::ResourceFulfillmentId>,
    losses: BTreeSet<&'a crate::ResourceLossId>,
    transfers: BTreeSet<&'a crate::ResourceTransferId>,
    participants: BTreeSet<&'a crate::CompletionLeaseAcquisitionId>,
    lease_receipts: BTreeSet<&'a u64>,
    pub(crate) maintenance_receipts: BTreeSet<&'a u64>,
    /// The detached reservations of each demand left in the reservation
    /// index: split takes each out of its demand's set, and the set out of
    /// the index once it is empty.
    reservations_by_demand: BTreeMap<&'a ResourceDemandId, BTreeSet<&'a ResourceReservationId>>,
}

impl<'a> Detached<'a> {
    pub(crate) fn of(state: &'a ResourceState) -> Self {
        use ResourceTerminalRecordKeyV1 as Key;
        let mut detached = Self::default();
        for key in state.terminal_archive_candidates.values() {
            match key {
                Key::Outcome(id) => {
                    detached.outcomes.insert(id);
                }
                Key::Demand(id) => {
                    detached.demands.insert(id);
                }
                Key::Reservation(id) => {
                    detached.reservations.insert(id);
                }
                Key::AllocationLeg(id) => {
                    detached.allocation_legs.insert(id);
                }
                Key::Consumption(id) => {
                    detached.consumptions.insert(id);
                }
                Key::Fulfillment(id) => {
                    detached.fulfillments.insert(id);
                }
                Key::Loss(id) => {
                    detached.losses.insert(id);
                }
                Key::Transfer(id) => {
                    detached.transfers.insert(id);
                }
                Key::ExternalCompletionParticipant(id) => {
                    detached.participants.insert(id);
                }
                Key::LeaseReceipt(id) => {
                    detached.lease_receipts.insert(id);
                }
                Key::ArchiveMaintenanceReceipt(id) => {
                    detached.maintenance_receipts.insert(id);
                }
            }
        }
        for id in &detached.reservations {
            if let Some(reservation) = state.reservations.get(*id) {
                detached
                    .reservations_by_demand
                    .entry(&reservation.demand)
                    .or_default()
                    .insert(*id);
            }
        }
        detached
    }
}

/// A map without the keys in `without`, encoded as the map is.
pub(crate) struct Without<'a, 'b, K, V> {
    pub(crate) map: &'a BTreeMap<K, V>,
    pub(crate) without: &'b BTreeSet<&'a K>,
}

impl<K: Ord + Serialize, V: Serialize> Serialize for Without<'_, '_, K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.without.is_empty() {
            return self.map.serialize(serializer);
        }
        serializer.collect_map(
            self.map
                .iter()
                .filter(|(key, _)| !self.without.contains(key)),
        )
    }
}

/// An empty map, as a taken map encodes.
struct EmptyMap;

impl Serialize for EmptyMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_map(Some(0))?.end()
    }
}

/// An empty list, as a taken list or pair list encodes.
pub(crate) struct EmptyList;

impl Serialize for EmptyList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(std::iter::empty::<()>())
    }
}

/// A map encoded as the list of its pairs, as the lease book's
/// `completion_target_lock_map` encodes it.
struct PairList<'a, K, V>(&'a BTreeMap<K, V>);

impl<K: Serialize, V: Serialize> Serialize for PairList<'_, K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter())
    }
}

/// The reservation index without the detached demands and reservations.
struct ReservationIndexView<'a, 'b> {
    index: &'a BTreeMap<ResourceDemandId, BTreeSet<ResourceReservationId>>,
    detached: &'b Detached<'a>,
}

impl Serialize for ReservationIndexView<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let detached = self.detached;
        if detached.demands.is_empty() && detached.reservations_by_demand.is_empty() {
            return self.index.serialize(serializer);
        }
        let mut map = serializer.serialize_map(None)?;
        for (demand, ids) in self.index {
            if detached.demands.contains(&demand) {
                continue;
            }
            match detached.reservations_by_demand.get(&demand) {
                None => map.serialize_entry(demand, ids)?,
                Some(without) => {
                    if ids.iter().all(|id| without.contains(&id)) {
                        continue;
                    }
                    map.serialize_entry(demand, &SetWithout { set: ids, without })?;
                }
            }
        }
        map.end()
    }
}

/// A set without the members in `without`.
struct SetWithout<'a, 'b, K> {
    set: &'a BTreeSet<K>,
    without: &'b BTreeSet<&'a K>,
}

impl<K: Ord + Serialize> Serialize for SetWithout<'_, '_, K> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.set.iter().filter(|id| !self.without.contains(id)))
    }
}

/// The live root split leaves, borrowed from the whole state: the fields of
/// [`ResourceState`], in its order and under its names and rules.
struct LiveRootView<'a, 'b> {
    state: &'a ResourceState,
    detached: &'b Detached<'a>,
    hot_terminal: &'b crate::ResourceHotTerminalLedgerV1,
    live: &'b crate::ResourceLiveLedgerV1,
}

impl Serialize for LiveRootView<'_, '_> {
    #[allow(clippy::too_many_lines)]
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let state = self.state;
        let detached = self.detached;
        // Destructured so a field added to the state does not compile here
        // until it is placed in the view.
        let ResourceState {
            format_version,
            state_revision,
            continuation,
            identity_evidence,
            limits,
            definitions: _,
            units: _,
            protected_floor_policies,
            accounts: _,
            demands,
            reservations,
            allocation_legs,
            transfers,
            consumptions,
            losses,
            fulfillments,
            outcomes,
            report_grants,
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
            demand_due_index,
            demand_expiry_index,
            reservation_by_demand,
            dirty_demands,
            active_transfers,
            terminal_archive_candidates: _,
            terminal_archive_waiting,
            archive_head,
            archive_retention_handles,
            archive_maintenance_receipts,
            conservation,
            next_admitted_sequence,
            hot_terminal: _,
            live: _,
            custodian_accounts: _,
            partition_probes: _,
            settling: _,
            undo: _,
            archive_horizon,
        } = state;
        let mut root = serializer.serialize_struct("ResourceState", 46)?;
        root.serialize_field("format_version", format_version)?;
        root.serialize_field("state_revision", state_revision)?;
        root.serialize_field("canwu_payload_required_evidence_continuation", continuation)?;
        root.serialize_field("canwu_identity_evidence_dependencies", identity_evidence)?;
        root.serialize_field("limits", limits)?;
        // Moved to live entries.
        root.serialize_field("definitions", &EmptyMap)?;
        root.serialize_field("units", &EmptyMap)?;
        root.serialize_field("protected_floor_policies", protected_floor_policies)?;
        root.serialize_field("accounts", &EmptyMap)?;
        root.serialize_field(
            "demands",
            &Without {
                map: demands,
                without: &detached.demands,
            },
        )?;
        root.serialize_field(
            "reservations",
            &Without {
                map: reservations,
                without: &detached.reservations,
            },
        )?;
        root.serialize_field(
            "allocation_legs",
            &Without {
                map: allocation_legs,
                without: &detached.allocation_legs,
            },
        )?;
        root.serialize_field(
            "transfers",
            &Without {
                map: transfers,
                without: &detached.transfers,
            },
        )?;
        root.serialize_field(
            "consumptions",
            &Without {
                map: consumptions,
                without: &detached.consumptions,
            },
        )?;
        root.serialize_field(
            "losses",
            &Without {
                map: losses,
                without: &detached.losses,
            },
        )?;
        root.serialize_field(
            "fulfillments",
            &Without {
                map: fulfillments,
                without: &detached.fulfillments,
            },
        )?;
        root.serialize_field(
            "outcomes",
            &Without {
                map: outcomes,
                without: &detached.outcomes,
            },
        )?;
        root.serialize_field("report_grants", report_grants)?;
        // `access_grants`: moved to live entries, and skipped when empty.
        root.serialize_field("observation_heads", observation_heads)?;
        root.serialize_field("observation_head_by_grant", observation_head_by_grant)?;
        root.serialize_field("report_dirty_grants", report_dirty_grants)?;
        root.serialize_field("report_due_index", report_due_index)?;
        root.serialize_field("report_cursor", report_cursor)?;
        root.serialize_field("run_budget", &RunBudgetView(run_budget))?;
        root.serialize_field(
            "completion_leases",
            &LeaseBookView {
                book: completion_leases,
                detached,
            },
        )?;
        root.serialize_field(
            "external_completion_participants",
            &ParticipantBookView {
                book: external_completion_participants,
                detached,
            },
        )?;
        root.serialize_field(
            "completion_report_reservations",
            completion_report_reservations,
        )?;
        root.serialize_field("completion_report_ready", completion_report_ready)?;
        root.serialize_field("demand_due_index", demand_due_index)?;
        root.serialize_field("demand_expiry_index", demand_expiry_index)?;
        root.serialize_field(
            "reservation_by_demand",
            &ReservationIndexView {
                index: reservation_by_demand,
                detached,
            },
        )?;
        root.serialize_field("dirty_demands", dirty_demands)?;
        root.serialize_field("active_transfers", active_transfers)?;
        // Moved to hot terminal entries.
        root.serialize_field("terminal_archive_candidates", &EmptyMap)?;
        if terminal_archive_waiting.is_empty() {
            root.skip_field("terminal_archive_waiting")?;
        } else {
            root.serialize_field("terminal_archive_waiting", terminal_archive_waiting)?;
        }
        root.serialize_field("archive_head", archive_head)?;
        root.serialize_field("archive_retention_handles", archive_retention_handles)?;
        root.serialize_field(
            "archive_maintenance_receipts",
            &Without {
                map: archive_maintenance_receipts,
                without: &detached.maintenance_receipts,
            },
        )?;
        root.serialize_field("conservation", conservation)?;
        root.serialize_field("next_admitted_sequence", next_admitted_sequence)?;
        root.serialize_field("hot_terminal", self.hot_terminal)?;
        root.serialize_field("live", self.live)?;
        // `custodian_accounts`: moved to live entries, and skipped when
        // empty.
        match archive_horizon {
            Some(horizon) => root.serialize_field("archive_horizon", horizon)?,
            None => root.skip_field("archive_horizon")?,
        }
        root.end()
    }
}

/// The run budget without its partitions, which split moves to live
/// entries.
pub(crate) struct RunBudgetView<'a>(pub(crate) &'a crate::RunBudgetRevisionV1);

impl Serialize for RunBudgetView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let crate::RunBudgetRevisionV1 {
            revision,
            total_completion_units,
            shared_pending_slots,
            partitions: _,
            semantic_digest,
        } = self.0;
        let mut budget = serializer.serialize_struct("RunBudgetRevisionV1", 5)?;
        budget.serialize_field("revision", revision)?;
        budget.serialize_field("total_completion_units", total_completion_units)?;
        budget.serialize_field("shared_pending_slots", shared_pending_slots)?;
        budget.serialize_field("partitions", &EmptyList)?;
        budget.serialize_field("semantic_digest", semantic_digest)?;
        budget.end()
    }
}

/// The lease book without its admission epochs, which split moves to live
/// entries with their partitions, and without its detached receipts.
pub(crate) struct LeaseBookView<'a, 'b> {
    pub(crate) book: &'a crate::CompletionLeaseBookV1,
    pub(crate) detached: &'b Detached<'a>,
}

impl Serialize for LeaseBookView<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let crate::CompletionLeaseBookV1 {
            acquisitions,
            grants,
            epochs: _,
            certificates,
            target_locks,
            expiry_due,
            receipts,
            reserved_units,
            next_sequence,
            batch_members,
        } = self.book;
        let mut book = serializer.serialize_struct("CompletionLeaseBookV1", 10)?;
        book.serialize_field("acquisitions", acquisitions)?;
        book.serialize_field("grants", grants)?;
        book.serialize_field("epochs", &EmptyList)?;
        book.serialize_field("certificates", certificates)?;
        book.serialize_field("target_locks", &PairList(target_locks))?;
        book.serialize_field("expiry_due", expiry_due)?;
        book.serialize_field(
            "receipts",
            &Without {
                map: receipts,
                without: &self.detached.lease_receipts,
            },
        )?;
        book.serialize_field("reserved_units", reserved_units)?;
        book.serialize_field("next_sequence", next_sequence)?;
        if batch_members.is_empty() {
            book.skip_field("batch_members")?;
        } else {
            book.serialize_field("batch_members", batch_members)?;
        }
        book.end()
    }
}

/// The participant book without its detached terminal grants.
pub(crate) struct ParticipantBookView<'a, 'b> {
    pub(crate) book: &'a crate::ExternalCompletionParticipantBookV1,
    pub(crate) detached: &'b Detached<'a>,
}

impl Serialize for ParticipantBookView<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let crate::ExternalCompletionParticipantBookV1 {
            grants,
            terminal_grants,
            target_locks,
            expiry_due,
            reserved_units,
        } = self.book;
        let mut book = serializer.serialize_struct("ExternalCompletionParticipantBookV1", 5)?;
        book.serialize_field("grants", grants)?;
        book.serialize_field(
            "terminal_grants",
            &Without {
                map: terminal_grants,
                without: &self.detached.participants,
            },
        )?;
        book.serialize_field("target_locks", &PairList(target_locks))?;
        book.serialize_field("expiry_due", expiry_due)?;
        book.serialize_field("reserved_units", reserved_units)?;
        book.end()
    }
}
