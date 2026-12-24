//! The running count of a root's persisted bytes (G-144, stage 2).
//!
//! `max_state_bytes` bounds the root as it persists: its live root encoded,
//! every hot terminal entry, and every live entry
//! ([`ResourceState::split_parts`]). On the plugin's fast path
//! ([`crate::settle::OperationChecks::Limits`]) each operation's limit check
//! used to count all of it again. It now reads a count kept beside the root,
//! which only the entries written since it last counted change.
//!
//! The count is split as split counts the root:
//!
//! - **The head**, the live root's encoding: two braces, a comma between
//!   fields, and each field's `"name":` and value. A map the key-level log
//!   covers ([`crate::undo`]) is counted entry by entry, `"key":value` as a
//!   JSON object holds it (keys that are not strings, `SimTime` and `u64`,
//!   are written as serde writes them), with its braces and commas; a set
//!   member by member; the due and expiry indexes member by member inside
//!   each instant. A record split moves out (an attached archive candidate)
//!   is left out of its map, and a reservation index entry left with no
//!   reservation is left out whole, as split leaves them. Every other field
//!   is compared with the copy the undo log takes when an operation starts,
//!   or between operations with the last operation's copy, and encoded
//!   again when it differs (the whole-field tier; the count keeps no copy
//!   of its own, item 1). The two ledgers are encoded every time,
//!   with the bytes and counts split would give them, so the decimal width
//!   of every number in them is counted: the hot ledger without its
//!   requester counts (`holder_counts`, counted entry by entry), the live
//!   ledger whole (its maps are keyed by protected-floor policy).
//! - **The hot terminal entries:** the ledger's bytes, and the encoded entry
//!   of each attached archive candidate, kept by its sequence.
//! - **The live entries:** the ledger's bytes, and the entry of each
//!   attached account, access grant and custodian index, kept by its key;
//!   the definitions, the units, and the run budget's partitions with their
//!   admission epochs are counted as three groups, again when their field
//!   differs.
//!
//! **What changes it.** Every write to a map of the key-level log goes
//! through the log's methods, which note the key as touched while a count is
//! kept, in an operation or between operations: a packet's attach, the
//! move-aside after a packet and the take-back before the end validation, an
//! archive commit, the expiry sweep, an output batch. Each count reads the
//! touched keys, counts each again from the root as it is, and clears them.
//! A take-back leaves the keys it restored touched, so the next count counts
//! them again from the restored root: the count follows the root back. A
//! take-back on the log notes every key (and hot-ledger requester) the
//! operation wrote again, as a count inside the operation (its limit check)
//! may have taken them, whether or not a count was kept when the operation
//! wrote them (review r1, S1: a count first built inside the operation); while
//! a whole-root copy is held, the keys each count takes are kept, and noted
//! again when the copy comes back (G-145; a count from the whole root since
//! the copy is dropped instead). The changes of the hot ledger's requester
//! counts are noted where the ledger counts a demand in or out.
//!
//! **Where it is kept.** On the root the plugin's fast path settles, from
//! the first limit check of the boundary, which counts the whole root once.
//! A whole-root copy put back in place (a take-back by copy, the expiry
//! sweep's step back) keeps the count and the touched keys; an output batch
//! hands the count to its candidate and takes it back when the batch does
//! not settle. Everywhere else (a host calling the public methods,
//! `OperationChecks::Full`, the fallback) the root keeps no count and
//! [`ResourceState::encoded_root_bytes`] counts as before.
//!
//! **Its checks.** Debug builds compare the count with the split copy's
//! after every operation of the fast path; every build compares the two once
//! per boundary, after the end validation (or without one, when the boundary
//! changed nothing), and a difference fails the fast attempt, so the
//! boundary settles again on the fallback, which records it (CM Design,
//! `<CMD-4>`). When the attempt fails before that end, they are compared
//! just before the fallback, whose record names the difference (G-147). A
//! count dropped earlier in the boundary (a copy
//! put back after it was counted from the whole root) is compared just
//! before the drop, and a count that fails where the copy counts differs
//! too: the end of the boundary reports such a difference first (review r1,
//! N1). As for the reservation tally, a drift that a later write to the same
//! key corrects within the boundary heals before these compares, and is
//! caught by the debug builds' per-operation compares and the unit tests'
//! per-step ones only.

use crate::root::encoded_len;
use crate::root_bytes::{
    Detached, EmptyList, LeaseBookView, ParticipantBookView, RunBudgetView, Without,
};
use crate::undo::FieldsAtEntry;
use crate::{
    ResourceAccessGrantId, ResourceAccountId, ResourceAllocationLegId, ResourceConsumptionId,
    ResourceCustodianAccountsV1, ResourceDemandId, ResourceError, ResourceFulfillmentId,
    ResourceHotTerminalLedgerV1, ResourceLiveEntryV1, ResourceLiveLedgerV1, ResourceLivePayloadV1,
    ResourceLiveRecordKeyV1, ResourceLossId, ResourceOperationKey, ResourceReservationId,
    ResourceRunBudgetPartitionEntryV1, ResourceState, ResourceTerminalRecordKeyV1,
    ResourceTransferId,
};
use canwu_api::{KnowledgeHolderRef, SimTime};
use serde::ser::{SerializeMap, SerializeStruct};
use serde::{Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

/// The encoded length of `value`.
fn len<T: Serialize>(value: &T) -> Result<usize, ResourceError> {
    usize::try_from(encoded_len(value)?).map_err(|_| ResourceError::Overflow)
}

/// One entry of a JSON object, written as a map of one entry.
struct Entry<'a, K, V>(&'a K, &'a V);

impl<K: Serialize, V: Serialize> Serialize for Entry<'_, K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(self.0, self.1)?;
        map.end()
    }
}

/// The length of `"key":value` as a JSON object holds it: the key written
/// as serde writes a map key (a `SimTime` or a `u64` as a quoted number).
fn entry_len<K: Serialize, V: Serialize>(key: &K, value: &V) -> Result<usize, ResourceError> {
    Ok(len(&Entry(key, value))?.saturating_sub(2))
}

/// The length of `"key":` as a JSON object holds it.
fn key_len<K: Serialize>(key: &K) -> Result<usize, ResourceError> {
    // `"key":0` less its value.
    Ok(entry_len(key, &0_u8)?.saturating_sub(1))
}

/// The entries of one JSON object or array, by key: the length of each, and
/// their sum.
struct MapBytes<K> {
    lens: BTreeMap<K, usize>,
    sum: usize,
}

impl<K> Default for MapBytes<K> {
    fn default() -> Self {
        Self {
            lens: BTreeMap::new(),
            sum: 0,
        }
    }
}

impl<K: Ord + Clone> MapBytes<K> {
    /// Counts the entry `key` as `len` bytes, or leaves it out.
    fn set(&mut self, key: &K, len: Option<usize>) {
        match len {
            Some(len) => {
                if let Some(old) = self.lens.get_mut(key) {
                    self.sum = self.sum - *old + len;
                    *old = len;
                } else {
                    self.lens.insert(key.clone(), len);
                    self.sum += len;
                }
            }
            None => {
                if let Some(old) = self.lens.remove(key) {
                    self.sum -= old;
                }
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.lens.is_empty()
    }

    /// Its encoded length: the braces or brackets, the entries, and a comma
    /// between each two (an empty one is `{}` or `[]`).
    fn value_len(&self) -> usize {
        2 + self.sum + self.lens.len().saturating_sub(1)
    }
}

/// An index of sets by instant (the due and the expiry index), counted
/// member by member inside each instant.
struct IndexBytes<T, K> {
    outer: MapBytes<T>,
    inner: BTreeMap<T, MapBytes<K>>,
}

impl<T, K> Default for IndexBytes<T, K> {
    fn default() -> Self {
        Self {
            outer: MapBytes::default(),
            inner: BTreeMap::new(),
        }
    }
}

impl<T: Ord + Clone + Serialize, K: Ord + Clone + Serialize> IndexBytes<T, K> {
    fn refresh(
        &mut self,
        index: &BTreeMap<T, BTreeSet<K>>,
        touched: IndexTouched<T, K>,
    ) -> Result<(), ResourceError> {
        let IndexTouched { mut keys, members } = touched;
        for (at, id) in members {
            if index.get(&at).is_some_and(|ids| ids.contains(&id)) {
                let member = len(&id)?;
                self.inner
                    .entry(at.clone())
                    .or_default()
                    .set(&id, Some(member));
            } else if let Some(inner) = self.inner.get_mut(&at) {
                inner.set(&id, None);
            }
            keys.insert(at);
        }
        for at in keys {
            if index.contains_key(&at) {
                let inner = self.inner.entry(at.clone()).or_default();
                let entry = key_len(&at)? + inner.value_len();
                self.outer.set(&at, Some(entry));
            } else {
                self.inner.remove(&at);
                self.outer.set(&at, None);
            }
        }
        Ok(())
    }
}

/// The instants and members of an index of sets written since they were
/// last counted.
pub(crate) struct IndexTouched<T, K> {
    pub(crate) keys: BTreeSet<T>,
    pub(crate) members: BTreeSet<(T, K)>,
}

impl<T, K> Default for IndexTouched<T, K> {
    fn default() -> Self {
        Self {
            keys: BTreeSet::new(),
            members: BTreeSet::new(),
        }
    }
}

impl<T: Ord + Clone, K: Ord + Clone> IndexTouched<T, K> {
    /// Adds `other`'s instants and members.
    pub(crate) fn extend(&mut self, other: &Self) {
        self.keys.extend(other.keys.iter().cloned());
        self.members.extend(other.members.iter().cloned());
    }

    /// Every instant and member of `index`.
    fn all(index: &BTreeMap<T, BTreeSet<K>>) -> Self {
        Self {
            keys: index.keys().cloned().collect(),
            members: index
                .iter()
                .flat_map(|(at, ids)| ids.iter().map(move |id| (at.clone(), id.clone())))
                .collect(),
        }
    }
}

/// The keys of the key-level log's maps written since the running count
/// last counted them ([`crate::undo::OperationUndo::take_touched`]).
#[derive(Default)]
pub(crate) struct Touched {
    pub(crate) accounts: BTreeSet<ResourceAccountId>,
    pub(crate) demands: BTreeSet<ResourceDemandId>,
    pub(crate) reservations: BTreeSet<ResourceReservationId>,
    pub(crate) allocation_legs: BTreeSet<ResourceAllocationLegId>,
    pub(crate) transfers: BTreeSet<ResourceTransferId>,
    pub(crate) consumptions: BTreeSet<ResourceConsumptionId>,
    pub(crate) losses: BTreeSet<ResourceLossId>,
    pub(crate) fulfillments: BTreeSet<ResourceFulfillmentId>,
    pub(crate) outcomes: BTreeSet<ResourceOperationKey>,
    pub(crate) access_grants: BTreeSet<ResourceAccessGrantId>,
    pub(crate) custodian_accounts: BTreeSet<KnowledgeHolderRef>,
    pub(crate) reservation_by_demand: BTreeSet<ResourceDemandId>,
    pub(crate) terminal_archive_candidates: BTreeSet<u64>,
    pub(crate) terminal_archive_waiting: BTreeSet<u64>,
    pub(crate) demand_due_index: IndexTouched<SimTime, ResourceDemandId>,
    pub(crate) demand_expiry_index: IndexTouched<SimTime, ResourceDemandId>,
    pub(crate) dirty_demands: BTreeSet<ResourceDemandId>,
    pub(crate) active_transfers: BTreeSet<ResourceTransferId>,
    pub(crate) hot_requesters: BTreeSet<KnowledgeHolderRef>,
}

impl Touched {
    /// Adds `other`'s keys (G-145: the keys a count took while a whole-root
    /// copy was held).
    pub(crate) fn extend(&mut self, other: &Self) {
        let Self {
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
        } = other;
        self.accounts.extend(accounts.iter().cloned());
        self.demands.extend(demands.iter().cloned());
        self.reservations.extend(reservations.iter().cloned());
        self.allocation_legs.extend(allocation_legs.iter().cloned());
        self.transfers.extend(transfers.iter().cloned());
        self.consumptions.extend(consumptions.iter().cloned());
        self.losses.extend(losses.iter().cloned());
        self.fulfillments.extend(fulfillments.iter().cloned());
        self.outcomes.extend(outcomes.iter().cloned());
        self.access_grants.extend(access_grants.iter().cloned());
        self.custodian_accounts
            .extend(custodian_accounts.iter().cloned());
        self.reservation_by_demand
            .extend(reservation_by_demand.iter().cloned());
        self.terminal_archive_candidates
            .extend(terminal_archive_candidates.iter().copied());
        self.terminal_archive_waiting
            .extend(terminal_archive_waiting.iter().copied());
        self.demand_due_index.extend(demand_due_index);
        self.demand_expiry_index.extend(demand_expiry_index);
        self.dirty_demands.extend(dirty_demands.iter().cloned());
        self.active_transfers
            .extend(active_transfers.iter().cloned());
        self.hot_requesters.extend(hot_requesters.iter().cloned());
    }

    /// Every key of `state`: what a count from the whole root counts.
    fn all(state: &ResourceState) -> Self {
        fn keys<K: Ord + Clone, V>(map: &BTreeMap<K, V>) -> BTreeSet<K> {
            map.keys().cloned().collect()
        }
        Self {
            accounts: keys(&state.accounts),
            demands: keys(&state.demands),
            reservations: keys(&state.reservations),
            allocation_legs: keys(&state.allocation_legs),
            transfers: keys(&state.transfers),
            consumptions: keys(&state.consumptions),
            losses: keys(&state.losses),
            fulfillments: keys(&state.fulfillments),
            outcomes: keys(&state.outcomes),
            access_grants: keys(&state.access_grants),
            custodian_accounts: keys(&state.custodian_accounts),
            reservation_by_demand: keys(&state.reservation_by_demand),
            terminal_archive_candidates: keys(&state.terminal_archive_candidates),
            terminal_archive_waiting: keys(&state.terminal_archive_waiting),
            demand_due_index: IndexTouched::all(&state.demand_due_index),
            demand_expiry_index: IndexTouched::all(&state.demand_expiry_index),
            dirty_demands: state.dirty_demands.clone(),
            active_transfers: state.active_transfers.clone(),
            hot_requesters: keys(&state.hot_terminal.demand_requesters),
        }
    }
}

/// The index of each field of the whole-field tier, in [`TierF`]'s lengths
/// and its masks (bit `1 << index`).
mod field {
    pub(super) const FORMAT_VERSION: usize = 0;
    pub(super) const STATE_REVISION: usize = 1;
    pub(super) const CONTINUATION: usize = 2;
    pub(super) const IDENTITY_EVIDENCE: usize = 3;
    pub(super) const LIMITS: usize = 4;
    pub(super) const PROTECTED_FLOOR_POLICIES: usize = 5;
    pub(super) const REPORT_GRANTS: usize = 6;
    pub(super) const OBSERVATION_HEADS: usize = 7;
    pub(super) const OBSERVATION_HEAD_BY_GRANT: usize = 8;
    pub(super) const REPORT_DIRTY_GRANTS: usize = 9;
    pub(super) const REPORT_DUE_INDEX: usize = 10;
    pub(super) const REPORT_CURSOR: usize = 11;
    pub(super) const COMPLETION_REPORT_RESERVATIONS: usize = 12;
    pub(super) const COMPLETION_REPORT_READY: usize = 13;
    pub(super) const ARCHIVE_HEAD: usize = 14;
    pub(super) const ARCHIVE_RETENTION_HANDLES: usize = 15;
    pub(super) const CONSERVATION: usize = 16;
    pub(super) const NEXT_ADMITTED_SEQUENCE: usize = 17;
    pub(super) const ARCHIVE_HORIZON: usize = 18;
    /// The fields above are encoded as they are.
    pub(super) const PLAIN: usize = 19;
    /// Encoded without its partitions.
    pub(super) const RUN_BUDGET: usize = 19;
    /// Encoded without its epochs and detached receipts.
    pub(super) const COMPLETION_LEASES: usize = 20;
    /// Encoded without its detached terminal grants.
    pub(super) const EXTERNAL_COMPLETION_PARTICIPANTS: usize = 21;
    /// Encoded without its detached receipts.
    pub(super) const ARCHIVE_MAINTENANCE_RECEIPTS: usize = 22;
    /// Counted as live entries, as a group.
    pub(super) const DEFINITIONS: usize = 23;
    pub(super) const UNITS: usize = 24;
    pub(super) const COUNT: usize = 25;
}

/// Every field of the whole-field tier.
const ALL_FIELDS: u32 = (1 << field::COUNT) - 1;

/// Applies `$m!(index, name)` to each field of the whole-field tier.
macro_rules! tier_f_fields {
    ($m:ident) => {
        $m!(field::FORMAT_VERSION, format_version);
        $m!(field::STATE_REVISION, state_revision);
        $m!(field::CONTINUATION, continuation);
        $m!(field::IDENTITY_EVIDENCE, identity_evidence);
        $m!(field::LIMITS, limits);
        $m!(field::PROTECTED_FLOOR_POLICIES, protected_floor_policies);
        $m!(field::REPORT_GRANTS, report_grants);
        $m!(field::OBSERVATION_HEADS, observation_heads);
        $m!(field::OBSERVATION_HEAD_BY_GRANT, observation_head_by_grant);
        $m!(field::REPORT_DIRTY_GRANTS, report_dirty_grants);
        $m!(field::REPORT_DUE_INDEX, report_due_index);
        $m!(field::REPORT_CURSOR, report_cursor);
        $m!(
            field::COMPLETION_REPORT_RESERVATIONS,
            completion_report_reservations
        );
        $m!(field::COMPLETION_REPORT_READY, completion_report_ready);
        $m!(field::ARCHIVE_HEAD, archive_head);
        $m!(field::ARCHIVE_RETENTION_HANDLES, archive_retention_handles);
        $m!(field::CONSERVATION, conservation);
        $m!(field::NEXT_ADMITTED_SEQUENCE, next_admitted_sequence);
        $m!(field::ARCHIVE_HORIZON, archive_horizon);
        $m!(field::RUN_BUDGET, run_budget);
        $m!(field::COMPLETION_LEASES, completion_leases);
        $m!(
            field::EXTERNAL_COMPLETION_PARTICIPANTS,
            external_completion_participants
        );
        $m!(
            field::ARCHIVE_MAINTENANCE_RECEIPTS,
            archive_maintenance_receipts
        );
        $m!(field::DEFINITIONS, definitions);
        $m!(field::UNITS, units);
    };
}

/// Whether `mask` holds the field `index`.
const fn has(mask: u32, index: usize) -> bool {
    mask & (1 << index) != 0
}

/// The fields of the whole-field tier in `mask` whose value in `state`
/// differs from their value in `fields`.
fn differing(fields: &FieldsAtEntry, state: &ResourceState, mask: u32) -> u32 {
    let mut differ = 0;
    macro_rules! compare {
        ($index:expr, $name:ident) => {
            if has(mask, $index) && fields.$name != state.$name {
                differ |= 1 << $index;
            }
        };
    }
    tier_f_fields!(compare);
    differ
}

/// Which fields of the whole-field tier that other counts read were encoded
/// again.
#[derive(Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)]
struct Changed {
    definitions: bool,
    units: bool,
    run_budget: bool,
    leases: bool,
    participants: bool,
    maintenance: bool,
}

impl Changed {
    fn all() -> Self {
        Self::of(ALL_FIELDS)
    }

    fn of(mask: u32) -> Self {
        Self {
            definitions: has(mask, field::DEFINITIONS),
            units: has(mask, field::UNITS),
            run_budget: has(mask, field::RUN_BUDGET),
            leases: has(mask, field::COMPLETION_LEASES),
            participants: has(mask, field::EXTERNAL_COMPLETION_PARTICIPANTS),
            maintenance: has(mask, field::ARCHIVE_MAINTENANCE_RECEIPTS),
        }
    }
}

/// The whole-field tier of the head: every field the key-level log does not
/// cover, and the definitions and units, which split moves to live entries.
///
/// It keeps each field's encoded length, and no copy of its own (G-144,
/// item 1). What it compares with is the copy the undo log takes when an
/// operation starts ([`FieldsAtEntry`]): during an operation, that copy;
/// between operations, the last operation's copy, which it keeps as its
/// `basis` and hands to the next operation's log, re-copying only the
/// fields that changed in between. A length is valid for the basis value
/// of its field unless the field is in `unknown` or `pending`.
struct TierF {
    /// The encoded length of each field (the groups have none).
    lens: [usize; field::COUNT],
    /// The copy of the last operation's log, outside an operation.
    basis: Option<Box<FieldsAtEntry>>,
    /// Outside an operation: fields whose length is not the basis value's.
    unknown: u32,
    /// During an operation: fields whose length is not the value it
    /// started with.
    in_operation: u32,
    /// Fields whose length is to be counted again at the next count.
    pending: u32,
}

impl TierF {
    /// Every field of `state`, encoded.
    fn of(state: &ResourceState) -> Result<Self, ResourceError> {
        let mut fields = Self {
            lens: [0; field::COUNT],
            basis: None,
            unknown: ALL_FIELDS,
            in_operation: ALL_FIELDS,
            pending: 0,
        };
        fields.encode(state, ALL_FIELDS)?;
        fields.encode_views(state, true, true, true)?;
        Ok(fields)
    }

    /// Encodes the fields in `mask` again but the three views that leave
    /// detached records out, which [`Self::encode_views`] encodes.
    fn encode(&mut self, state: &ResourceState, mask: u32) -> Result<Changed, ResourceError> {
        macro_rules! plain {
            ($index:expr, $name:ident) => {
                if $index < field::PLAIN && has(mask, $index) {
                    self.lens[$index] = len(&state.$name)?;
                }
            };
        }
        tier_f_fields!(plain);
        if has(mask, field::RUN_BUDGET) {
            self.lens[field::RUN_BUDGET] = len(&RunBudgetView(&state.run_budget))?;
        }
        Ok(Changed::of(mask))
    }

    /// Encodes again every field of `state` that may differ from what was
    /// counted, and says which of those other counts read.
    fn sync(&mut self, state: &ResourceState) -> Result<Changed, ResourceError> {
        let pending = std::mem::take(&mut self.pending);
        let mask = if let Some(start) = state.undo.fields_at_start() {
            // During an operation: what differs from its start, and what was
            // counted at another value since.
            let differ = differing(start, state, ALL_FIELDS);
            let mask = differ | self.in_operation | pending;
            self.in_operation = differ;
            mask
        } else if let Some(basis) = &self.basis {
            let mask = self.unknown | pending | differing(basis, state, ALL_FIELDS & !self.unknown);
            self.unknown |= mask;
            mask
        } else {
            self.unknown = ALL_FIELDS;
            ALL_FIELDS
        };
        self.encode(state, mask)
    }

    /// The fields the operation starting on `state` copies for its undo
    /// log: the basis, with the fields that changed since it was taken (or
    /// that were counted at another value) copied again. Those are counted
    /// again at the next count.
    fn at_start(&mut self, state: &ResourceState) -> FieldsAtEntry {
        let Some(basis) = self.basis.take() else {
            self.pending = ALL_FIELDS;
            self.unknown = 0;
            self.in_operation = 0;
            return FieldsAtEntry::of(state);
        };
        let mut fields = *basis;
        let copy_again = self.unknown | differing(&fields, state, ALL_FIELDS & !self.unknown);
        macro_rules! take {
            ($index:expr, $name:ident) => {
                if has(copy_again, $index) {
                    fields.$name.clone_from(&state.$name);
                }
            };
        }
        tier_f_fields!(take);
        // Not counted here: the ledgers are read from the root each count.
        fields.hot_terminal.clone_from(&state.hot_terminal);
        fields.live.clone_from(&state.live);
        self.pending |= copy_again;
        self.unknown = 0;
        self.in_operation = 0;
        fields
    }

    /// The operation whose log copied `fields` at its start ended: that copy
    /// is the basis now, and what was counted at another value is unknown.
    fn after_operation(&mut self, fields: Box<FieldsAtEntry>) {
        self.basis = Some(fields);
        self.unknown = self.in_operation;
        self.in_operation = 0;
    }

    /// Another whole root took this one's place: nothing is known.
    fn forget(&mut self) {
        self.basis = None;
        self.unknown = ALL_FIELDS;
        self.in_operation = ALL_FIELDS;
    }

    /// Encodes again the views that leave detached records out, those whose
    /// field or detached records changed.
    #[allow(clippy::fn_params_excessive_bools)]
    fn encode_views(
        &mut self,
        state: &ResourceState,
        leases: bool,
        participants: bool,
        maintenance: bool,
    ) -> Result<(), ResourceError> {
        if !(leases || participants || maintenance) {
            return Ok(());
        }
        let detached = Detached::of(state);
        if leases {
            self.lens[field::COMPLETION_LEASES] = len(&LeaseBookView {
                book: &state.completion_leases,
                detached: &detached,
            })?;
        }
        if participants {
            self.lens[field::EXTERNAL_COMPLETION_PARTICIPANTS] = len(&ParticipantBookView {
                book: &state.external_completion_participants,
                detached: &detached,
            })?;
        }
        if maintenance {
            self.lens[field::ARCHIVE_MAINTENANCE_RECEIPTS] = len(&Without {
                map: &state.archive_maintenance_receipts,
                without: &detached.maintenance_receipts,
            })?;
        }
        Ok(())
    }
}

/// The hot ledger as the head holds it, with `bytes` as split counts them
/// and its requester counts left empty, which the running count counts
/// entry by entry.
struct HotLedgerHead<'a> {
    ledger: &'a ResourceHotTerminalLedgerV1,
    bytes: u64,
}

impl Serialize for HotLedgerHead<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Destructured so a field added to the ledger does not compile here
        // until it is placed in the view.
        let ResourceHotTerminalLedgerV1 {
            records,
            outcomes,
            transfers,
            applied_archive_maintenance_receipts,
            bytes: _,
            demand_requesters: _,
            demand_floor_policies,
        } = self.ledger;
        let mut ledger = serializer.serialize_struct("ResourceHotTerminalLedgerV1", 7)?;
        ledger.serialize_field("records", records)?;
        ledger.serialize_field("outcomes", outcomes)?;
        ledger.serialize_field("transfers", transfers)?;
        ledger.serialize_field(
            "applied_archive_maintenance_receipts",
            applied_archive_maintenance_receipts,
        )?;
        ledger.serialize_field("bytes", &self.bytes)?;
        ledger.serialize_field("demand_requesters", &EmptyList)?;
        ledger.serialize_field("demand_floor_policies", demand_floor_policies)?;
        ledger.end()
    }
}

/// A set without the members in `without`.
struct Filtered<'a, K> {
    set: &'a BTreeSet<K>,
    without: &'a BTreeSet<K>,
}

impl<K: Ord + Serialize> Serialize for Filtered<'_, K> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.set.iter().filter(|id| !self.without.contains(id)))
    }
}

/// The fields of a JSON object, counted as they are added.
#[derive(Default)]
struct Head {
    fields: usize,
    bytes: usize,
}

impl Head {
    /// A field `"name":value` whose value is `value` bytes.
    fn field(&mut self, name: &str, value: usize) {
        self.fields += 1;
        self.bytes += name.len() + 3 + value;
    }

    fn len(&self) -> usize {
        2 + self.bytes + self.fields.saturating_sub(1)
    }
}

/// The live entry of one record, counted in a ledger of its own.
fn live_entry_ledger(
    key: ResourceLiveRecordKeyV1,
    payload: ResourceLivePayloadV1,
) -> Result<ResourceLiveLedgerV1, ResourceError> {
    let entry = ResourceLiveEntryV1 { key, payload };
    let size = encoded_len(&entry)?;
    let mut ledger = ResourceLiveLedgerV1::default();
    ledger.count(&entry.payload, size, true)?;
    Ok(ledger)
}

/// The live entries of the run budget's partitions, each with the admission
/// epoch of its key when it is the first partition of that key, as split
/// takes the epochs out of the book.
fn partitions_ledger(state: &ResourceState) -> Result<ResourceLiveLedgerV1, ResourceError> {
    let mut ledger = ResourceLiveLedgerV1::default();
    let mut taken = BTreeSet::new();
    for partition in &state.run_budget.partitions {
        let key = partition.key();
        let epoch_key = (key.authority.clone(), key.operation_namespace.clone());
        let epoch = match state.completion_leases.epochs.get(&epoch_key) {
            Some(epoch) if taken.insert(epoch_key) => Some(epoch.clone()),
            _ => None,
        };
        let entry = ResourceLiveEntryV1 {
            key: ResourceLiveRecordKeyV1::Partition(key),
            payload: ResourceLivePayloadV1::Partition(ResourceRunBudgetPartitionEntryV1 {
                partition: partition.clone(),
                epoch,
            }),
        };
        let size = encoded_len(&entry)?;
        ledger.count(&entry.payload, size, true)?;
    }
    if taken.len() != state.completion_leases.epochs.len() {
        return Err(ResourceError::InvalidDefinition(
            "a completion admission epoch names no run budget partition".to_owned(),
        ));
    }
    Ok(ledger)
}

/// The live entries of `entries`, in one ledger.
fn group_ledger(
    entries: impl Iterator<Item = (ResourceLiveRecordKeyV1, ResourceLivePayloadV1)>,
) -> Result<ResourceLiveLedgerV1, ResourceError> {
    let mut ledger = ResourceLiveLedgerV1::default();
    for (key, payload) in entries {
        let entry = ResourceLiveEntryV1 { key, payload };
        let size = encoded_len(&entry)?;
        ledger.count(&entry.payload, size, true)?;
    }
    Ok(ledger)
}

/// The records split moves out of the live root, by the head map that holds
/// each, from the detached keys whose status changed.
#[derive(Default)]
struct DetachChanged {
    demands: BTreeSet<ResourceDemandId>,
    reservations: BTreeSet<ResourceReservationId>,
    allocation_legs: BTreeSet<ResourceAllocationLegId>,
    transfers: BTreeSet<ResourceTransferId>,
    consumptions: BTreeSet<ResourceConsumptionId>,
    losses: BTreeSet<ResourceLossId>,
    fulfillments: BTreeSet<ResourceFulfillmentId>,
    outcomes: BTreeSet<ResourceOperationKey>,
    participants: bool,
    leases: bool,
    maintenance: bool,
}

impl DetachChanged {
    fn of(keys: BTreeSet<ResourceTerminalRecordKeyV1>) -> Self {
        use ResourceTerminalRecordKeyV1 as Key;
        let mut changed = Self::default();
        for key in keys {
            match key {
                Key::Demand(id) => {
                    changed.demands.insert(id);
                }
                Key::Reservation(id) => {
                    changed.reservations.insert(id);
                }
                Key::AllocationLeg(id) => {
                    changed.allocation_legs.insert(id);
                }
                Key::Transfer(id) => {
                    changed.transfers.insert(id);
                }
                Key::Consumption(id) => {
                    changed.consumptions.insert(id);
                }
                Key::Loss(id) => {
                    changed.losses.insert(id);
                }
                Key::Fulfillment(id) => {
                    changed.fulfillments.insert(id);
                }
                Key::Outcome(id) => {
                    changed.outcomes.insert(id);
                }
                Key::ExternalCompletionParticipant(_) => changed.participants = true,
                Key::LeaseReceipt(_) => changed.leases = true,
                Key::ArchiveMaintenanceReceipt(_) => changed.maintenance = true,
            }
        }
        changed
    }
}

/// Counts the entries `ids` of the record map `map` again into `bytes`: a
/// record split moves out (`detached`) is left out.
fn records<'k, K, V>(
    bytes: &mut MapBytes<K>,
    map: &BTreeMap<K, V>,
    ids: impl IntoIterator<Item = &'k K>,
    detached: impl Fn(&K) -> bool,
) -> Result<(), ResourceError>
where
    K: Ord + Clone + Serialize + 'k,
    V: Serialize,
{
    for id in ids {
        let entry = match map.get(id) {
            Some(value) if !detached(id) => Some(entry_len(id, value)?),
            _ => None,
        };
        bytes.set(id, entry);
    }
    Ok(())
}

/// Everything the running count keeps by key.
#[derive(Default)]
struct Keyed {
    /// The encoded hot terminal entry of each attached archive candidate.
    hot: MapBytes<u64>,
    /// The key of each candidate counted, and the candidates of each key.
    hot_keys: BTreeMap<u64, ResourceTerminalRecordKeyV1>,
    hot_by_key: BTreeMap<ResourceTerminalRecordKeyV1, BTreeSet<u64>>,
    /// The demand of each detached reservation whose record is attached,
    /// and the detached reservations of each demand: split leaves those out
    /// of the demand's reservation index entry.
    detached_reservations: BTreeMap<ResourceReservationId, ResourceDemandId>,
    detached_by_demand: BTreeMap<ResourceDemandId, BTreeSet<ResourceReservationId>>,
    demands: MapBytes<ResourceDemandId>,
    reservations: MapBytes<ResourceReservationId>,
    allocation_legs: MapBytes<ResourceAllocationLegId>,
    transfers: MapBytes<ResourceTransferId>,
    consumptions: MapBytes<ResourceConsumptionId>,
    losses: MapBytes<ResourceLossId>,
    fulfillments: MapBytes<ResourceFulfillmentId>,
    outcomes: MapBytes<ResourceOperationKey>,
    reservation_by_demand: MapBytes<ResourceDemandId>,
    demand_due_index: IndexBytes<SimTime, ResourceDemandId>,
    demand_expiry_index: IndexBytes<SimTime, ResourceDemandId>,
    dirty_demands: MapBytes<ResourceDemandId>,
    active_transfers: MapBytes<ResourceTransferId>,
    terminal_archive_waiting: MapBytes<u64>,
    /// The hot ledger's requester counts, each `[holder,count]`.
    hot_requesters: MapBytes<KnowledgeHolderRef>,
    /// The live entry of each attached account, access grant and custodian
    /// index, and the three groups.
    live_entries: BTreeMap<ResourceLiveRecordKeyV1, ResourceLiveLedgerV1>,
    definitions: ResourceLiveLedgerV1,
    units: ResourceLiveLedgerV1,
    partitions: ResourceLiveLedgerV1,
    /// Every live entry counted: the sum of the entries and the groups.
    attached: ResourceLiveLedgerV1,
}

impl Keyed {
    fn is_detached(&self, key: &ResourceTerminalRecordKeyV1) -> bool {
        self.hot_by_key.contains_key(key)
    }

    /// Counts the candidates `sequences` again; returns the keys whose
    /// detached status may have changed.
    fn refresh_hot(
        &mut self,
        state: &ResourceState,
        sequences: &BTreeSet<u64>,
    ) -> Result<BTreeSet<ResourceTerminalRecordKeyV1>, ResourceError> {
        let mut changed = BTreeSet::new();
        for sequence in sequences {
            if let Some(old) = self.hot_keys.remove(sequence)
                && let Some(counted) = self.hot_by_key.get_mut(&old)
            {
                counted.remove(sequence);
                if counted.is_empty() {
                    self.hot_by_key.remove(&old);
                    changed.insert(old);
                }
            }
            self.hot.set(sequence, None);
            if let Some(key) = state.terminal_archive_candidates.get(sequence) {
                let entry = state.hot_terminal_entry(*sequence, key)?.encoded_len()?;
                let entry = usize::try_from(entry).map_err(|_| ResourceError::Overflow)?;
                self.hot.set(sequence, Some(entry));
                self.hot_keys.insert(*sequence, key.clone());
                let counted = self.hot_by_key.entry(key.clone()).or_default();
                if counted.is_empty() {
                    changed.insert(key.clone());
                }
                counted.insert(*sequence);
            }
        }
        Ok(changed)
    }

    /// Notes again whether the reservation `id` is detached, and under which
    /// demand; the demands whose index entry that changes go to `demands`.
    fn refresh_detached_reservation(
        &mut self,
        state: &ResourceState,
        id: &ResourceReservationId,
        demands: &mut BTreeSet<ResourceDemandId>,
    ) {
        if let Some(old) = self.detached_reservations.remove(id) {
            if let Some(ids) = self.detached_by_demand.get_mut(&old) {
                ids.remove(id);
                if ids.is_empty() {
                    self.detached_by_demand.remove(&old);
                }
            }
            demands.insert(old);
        }
        if self.is_detached(&ResourceTerminalRecordKeyV1::Reservation(id.clone()))
            && let Some(reservation) = state.reservations.get(id)
        {
            self.detached_reservations
                .insert(id.clone(), reservation.demand.clone());
            self.detached_by_demand
                .entry(reservation.demand.clone())
                .or_default()
                .insert(id.clone());
            demands.insert(reservation.demand.clone());
        }
    }

    /// Counts the live entry `key` again, from `payload` when the record is
    /// attached.
    fn refresh_live(
        &mut self,
        key: ResourceLiveRecordKeyV1,
        payload: Option<ResourceLivePayloadV1>,
    ) -> Result<(), ResourceError> {
        if let Some(old) = self.live_entries.remove(&key) {
            self.attached.merge(&old, false)?;
        }
        if let Some(payload) = payload {
            let ledger = live_entry_ledger(key.clone(), payload)?;
            self.attached.merge(&ledger, true)?;
            self.live_entries.insert(key, ledger);
        }
        Ok(())
    }
}

/// Replaces the group `group` of `attached` with `new`.
fn replace_group(
    attached: &mut ResourceLiveLedgerV1,
    group: &mut ResourceLiveLedgerV1,
    new: ResourceLiveLedgerV1,
) -> Result<(), ResourceError> {
    attached.merge(group, false)?;
    attached.merge(&new, true)?;
    *group = new;
    Ok(())
}

/// The running count of a root's persisted bytes (see the module
/// documentation).
pub(crate) struct RunningBytes {
    fields: TierF,
    keyed: Keyed,
}

impl RunningBytes {
    /// The fields the operation starting on `state` copies for its undo
    /// log, from the copy the count compares with (item 1).
    pub(crate) fn fields_at_start(&mut self, state: &ResourceState) -> FieldsAtEntry {
        self.fields.at_start(state)
    }

    /// The operation whose log copied `fields` at its start ended.
    pub(crate) fn after_operation(&mut self, fields: Box<FieldsAtEntry>) {
        self.fields.after_operation(fields);
    }

    /// Another whole root took this one's place.
    pub(crate) fn forget_fields(&mut self) {
        self.fields.forget();
    }

    /// The whole-field tier of `state`, encoded; nothing counted by key yet.
    fn new(state: &ResourceState) -> Result<Self, ResourceError> {
        Ok(Self {
            fields: TierF::of(state)?,
            keyed: Keyed::default(),
        })
    }

    /// Counts the `touched` keys of `state` again, and every field of the
    /// whole-field tier that changed (every group when `all`), and returns
    /// the root's persisted bytes.
    #[allow(clippy::too_many_lines)]
    fn refresh(
        &mut self,
        state: &ResourceState,
        touched: Touched,
        all: bool,
    ) -> Result<usize, ResourceError> {
        use ResourceTerminalRecordKeyV1 as Key;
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
        } = touched;
        // A count from the whole root has just encoded every field.
        let synced = if all {
            Changed::default()
        } else {
            self.fields.sync(state)?
        };
        let changed = if all { Changed::all() } else { synced };
        let keyed = &mut self.keyed;

        // The hot terminal entries: the candidates touched, and those whose
        // record (or, for a demand, reservation list) was written.
        let mut sequences = terminal_archive_candidates;
        {
            let hot_by_key = &keyed.hot_by_key;
            let mut of = |key: Key| {
                if let Some(counted) = hot_by_key.get(&key) {
                    sequences.extend(counted.iter().copied());
                }
            };
            for id in demands.iter().chain(&reservation_by_demand) {
                of(Key::Demand(id.clone()));
            }
            for id in &reservations {
                of(Key::Reservation(id.clone()));
            }
            for id in &allocation_legs {
                of(Key::AllocationLeg(id.clone()));
            }
            for id in &transfers {
                of(Key::Transfer(id.clone()));
            }
            for id in &consumptions {
                of(Key::Consumption(id.clone()));
            }
            for id in &losses {
                of(Key::Loss(id.clone()));
            }
            for id in &fulfillments {
                of(Key::Fulfillment(id.clone()));
            }
            for id in &outcomes {
                of(Key::Outcome(id.clone()));
            }
        }
        if changed.participants || changed.leases || changed.maintenance {
            for (sequence, key) in &keyed.hot_keys {
                let encoded_again = match key {
                    Key::ExternalCompletionParticipant(_) => changed.participants,
                    Key::LeaseReceipt(_) => changed.leases,
                    Key::ArchiveMaintenanceReceipt(_) => changed.maintenance,
                    _ => false,
                };
                if encoded_again {
                    sequences.insert(*sequence);
                }
            }
        }
        let detach = DetachChanged::of(keyed.refresh_hot(state, &sequences)?);

        // The reservations split leaves out of their demand's index entry.
        let mut index_demands = reservation_by_demand;
        index_demands.extend(detach.demands.iter().cloned());
        for id in reservations.iter().chain(&detach.reservations) {
            keyed.refresh_detached_reservation(state, id, &mut index_demands);
        }

        let Keyed {
            hot: _,
            hot_keys: _,
            hot_by_key,
            detached_reservations: _,
            detached_by_demand,
            demands: demand_bytes,
            reservations: reservation_bytes,
            allocation_legs: allocation_leg_bytes,
            transfers: transfer_bytes,
            consumptions: consumption_bytes,
            losses: loss_bytes,
            fulfillments: fulfillment_bytes,
            outcomes: outcome_bytes,
            reservation_by_demand: index_bytes,
            demand_due_index: due_bytes,
            demand_expiry_index: expiry_bytes,
            dirty_demands: dirty_bytes,
            active_transfers: active_bytes,
            terminal_archive_waiting: waiting_bytes,
            hot_requesters: requester_bytes,
            live_entries: _,
            definitions: _,
            units: _,
            partitions: _,
            attached: _,
        } = &mut *keyed;
        let detached = |key: Key| hot_by_key.contains_key(&key);

        // The record maps of the head.
        records(
            demand_bytes,
            &state.demands,
            demands.iter().chain(&detach.demands),
            |id| detached(Key::Demand(id.clone())),
        )?;
        records(
            reservation_bytes,
            &state.reservations,
            reservations.iter().chain(&detach.reservations),
            |id| detached(Key::Reservation(id.clone())),
        )?;
        records(
            allocation_leg_bytes,
            &state.allocation_legs,
            allocation_legs.iter().chain(&detach.allocation_legs),
            |id| detached(Key::AllocationLeg(id.clone())),
        )?;
        records(
            transfer_bytes,
            &state.transfers,
            transfers.iter().chain(&detach.transfers),
            |id| detached(Key::Transfer(id.clone())),
        )?;
        records(
            consumption_bytes,
            &state.consumptions,
            consumptions.iter().chain(&detach.consumptions),
            |id| detached(Key::Consumption(id.clone())),
        )?;
        records(
            loss_bytes,
            &state.losses,
            losses.iter().chain(&detach.losses),
            |id| detached(Key::Loss(id.clone())),
        )?;
        records(
            fulfillment_bytes,
            &state.fulfillments,
            fulfillments.iter().chain(&detach.fulfillments),
            |id| detached(Key::Fulfillment(id.clone())),
        )?;
        records(
            outcome_bytes,
            &state.outcomes,
            outcomes.iter().chain(&detach.outcomes),
            |id| detached(Key::Outcome(id.clone())),
        )?;

        // The reservation index, without detached demands and reservations:
        // an entry left with none of its reservations is left out whole.
        for demand in &index_demands {
            let entry = if detached(Key::Demand(demand.clone())) {
                None
            } else {
                match state.reservation_by_demand.get(demand) {
                    None => None,
                    Some(ids) => match detached_by_demand.get(demand) {
                        None => Some(entry_len(demand, ids)?),
                        Some(without) if ids.iter().all(|id| without.contains(id)) => None,
                        Some(without) => Some(entry_len(demand, &Filtered { set: ids, without })?),
                    },
                }
            };
            index_bytes.set(demand, entry);
        }

        // The indexes and sets.
        due_bytes.refresh(&state.demand_due_index, demand_due_index)?;
        expiry_bytes.refresh(&state.demand_expiry_index, demand_expiry_index)?;
        for id in &dirty_demands {
            let member = if state.dirty_demands.contains(id) {
                Some(len(id)?)
            } else {
                None
            };
            dirty_bytes.set(id, member);
        }
        for id in &active_transfers {
            let member = if state.active_transfers.contains(id) {
                Some(len(id)?)
            } else {
                None
            };
            active_bytes.set(id, member);
        }
        for sequence in &terminal_archive_waiting {
            let entry = match state.terminal_archive_waiting.get(sequence) {
                Some(key) => Some(entry_len(sequence, key)?),
                None => None,
            };
            waiting_bytes.set(sequence, entry);
        }
        // The ledger's requester counts, `[holder,count]` each.
        for holder in &hot_requesters {
            let entry = match state.hot_terminal.demand_requesters.get(holder) {
                Some(count) => Some(len(&(holder, count))?),
                None => None,
            };
            requester_bytes.set(holder, entry);
        }

        // The live entries.
        for id in accounts {
            let payload = state
                .accounts
                .get(&id)
                .map(|account| ResourceLivePayloadV1::Account(account.clone()));
            keyed.refresh_live(ResourceLiveRecordKeyV1::Account(id), payload)?;
        }
        for id in access_grants {
            let payload = state
                .access_grants
                .get(&id)
                .map(|grant| ResourceLivePayloadV1::AccessGrant(grant.clone()));
            keyed.refresh_live(ResourceLiveRecordKeyV1::AccessGrant(id), payload)?;
        }
        for holder in custodian_accounts {
            let payload = state.custodian_accounts.get(&holder).map(|accounts| {
                ResourceLivePayloadV1::Custodian(ResourceCustodianAccountsV1 {
                    holder: holder.clone(),
                    accounts: accounts.clone(),
                })
            });
            keyed.refresh_live(ResourceLiveRecordKeyV1::Custodian(holder), payload)?;
        }
        if changed.definitions {
            let new = group_ledger(state.definitions.iter().map(|(id, value)| {
                (
                    ResourceLiveRecordKeyV1::Definition(id.clone()),
                    ResourceLivePayloadV1::Definition(value.clone()),
                )
            }))?;
            replace_group(&mut keyed.attached, &mut keyed.definitions, new)?;
        }
        if changed.units {
            let new = group_ledger(state.units.iter().map(|(id, value)| {
                (
                    ResourceLiveRecordKeyV1::Unit(id.clone()),
                    ResourceLivePayloadV1::Unit(value.clone()),
                )
            }))?;
            replace_group(&mut keyed.attached, &mut keyed.units, new)?;
        }
        if changed.run_budget || changed.leases {
            let new = partitions_ledger(state)?;
            replace_group(&mut keyed.attached, &mut keyed.partitions, new)?;
        }

        // The views that leave detached records out.
        self.fields.encode_views(
            state,
            synced.leases || detach.leases,
            synced.participants || detach.participants,
            synced.maintenance || detach.maintenance,
        )?;
        self.total(state)
    }

    /// The root's persisted bytes, from what is counted.
    #[allow(clippy::too_many_lines)]
    fn total(&self, state: &ResourceState) -> Result<usize, ResourceError> {
        let fields = &self.fields;
        let keyed = &self.keyed;
        let hot_entries = u64::try_from(keyed.hot.sum).map_err(|_| ResourceError::Overflow)?;
        let hot_bytes = state
            .hot_terminal
            .bytes
            .checked_add(hot_entries)
            .ok_or(ResourceError::Overflow)?;
        let mut live = state.live.clone();
        live.merge(&keyed.attached, true)?;
        let hot_ledger = len(&HotLedgerHead {
            ledger: &state.hot_terminal,
            bytes: hot_bytes,
        })?
        .saturating_sub(2)
            + keyed.hot_requesters.value_len();
        let live_ledger = len(&live)?;
        // In the order of the live root's fields.
        let mut head = Head::default();
        head.field("format_version", fields.lens[field::FORMAT_VERSION]);
        head.field("state_revision", fields.lens[field::STATE_REVISION]);
        head.field(
            "canwu_payload_required_evidence_continuation",
            fields.lens[field::CONTINUATION],
        );
        head.field(
            "canwu_identity_evidence_dependencies",
            fields.lens[field::IDENTITY_EVIDENCE],
        );
        head.field("limits", fields.lens[field::LIMITS]);
        // Moved to live entries.
        head.field("definitions", 2);
        head.field("units", 2);
        head.field(
            "protected_floor_policies",
            fields.lens[field::PROTECTED_FLOOR_POLICIES],
        );
        head.field("accounts", 2);
        head.field("demands", keyed.demands.value_len());
        head.field("reservations", keyed.reservations.value_len());
        head.field("allocation_legs", keyed.allocation_legs.value_len());
        head.field("transfers", keyed.transfers.value_len());
        head.field("consumptions", keyed.consumptions.value_len());
        head.field("losses", keyed.losses.value_len());
        head.field("fulfillments", keyed.fulfillments.value_len());
        head.field("outcomes", keyed.outcomes.value_len());
        head.field("report_grants", fields.lens[field::REPORT_GRANTS]);
        // `access_grants`: moved to live entries, and skipped when empty.
        head.field("observation_heads", fields.lens[field::OBSERVATION_HEADS]);
        head.field(
            "observation_head_by_grant",
            fields.lens[field::OBSERVATION_HEAD_BY_GRANT],
        );
        head.field(
            "report_dirty_grants",
            fields.lens[field::REPORT_DIRTY_GRANTS],
        );
        head.field("report_due_index", fields.lens[field::REPORT_DUE_INDEX]);
        head.field("report_cursor", fields.lens[field::REPORT_CURSOR]);
        head.field("run_budget", fields.lens[field::RUN_BUDGET]);
        head.field("completion_leases", fields.lens[field::COMPLETION_LEASES]);
        head.field(
            "external_completion_participants",
            fields.lens[field::EXTERNAL_COMPLETION_PARTICIPANTS],
        );
        head.field(
            "completion_report_reservations",
            fields.lens[field::COMPLETION_REPORT_RESERVATIONS],
        );
        head.field(
            "completion_report_ready",
            fields.lens[field::COMPLETION_REPORT_READY],
        );
        head.field("demand_due_index", keyed.demand_due_index.outer.value_len());
        head.field(
            "demand_expiry_index",
            keyed.demand_expiry_index.outer.value_len(),
        );
        head.field(
            "reservation_by_demand",
            keyed.reservation_by_demand.value_len(),
        );
        head.field("dirty_demands", keyed.dirty_demands.value_len());
        head.field("active_transfers", keyed.active_transfers.value_len());
        // Moved to hot terminal entries.
        head.field("terminal_archive_candidates", 2);
        if !keyed.terminal_archive_waiting.is_empty() {
            head.field(
                "terminal_archive_waiting",
                keyed.terminal_archive_waiting.value_len(),
            );
        }
        head.field("archive_head", fields.lens[field::ARCHIVE_HEAD]);
        head.field(
            "archive_retention_handles",
            fields.lens[field::ARCHIVE_RETENTION_HANDLES],
        );
        head.field(
            "archive_maintenance_receipts",
            fields.lens[field::ARCHIVE_MAINTENANCE_RECEIPTS],
        );
        head.field("conservation", fields.lens[field::CONSERVATION]);
        head.field(
            "next_admitted_sequence",
            fields.lens[field::NEXT_ADMITTED_SEQUENCE],
        );
        head.field("hot_terminal", hot_ledger);
        head.field("live", live_ledger);
        // `custodian_accounts`: moved to live entries, and skipped when
        // empty.
        if state.archive_horizon.is_some() {
            head.field("archive_horizon", fields.lens[field::ARCHIVE_HORIZON]);
        }
        usize::try_from(hot_bytes)
            .ok()
            .and_then(|bytes| bytes.checked_add(head.len()))
            .and_then(|bytes| {
                usize::try_from(live.bytes)
                    .ok()
                    .and_then(|live| bytes.checked_add(live))
            })
            .ok_or(ResourceError::Overflow)
    }
}

impl ResourceState {
    /// The root's persisted bytes, as [`Self::encoded_root_bytes`] counts
    /// them, from the running count: counted from the whole root the first
    /// time, and from the keys touched since every time after. An error
    /// drops the count, so the next call counts the whole root again.
    pub(crate) fn running_root_bytes(&mut self) -> Result<usize, ResourceError> {
        let counted = if let Some(running) = self.undo.running.take() {
            let touched = self.undo.take_touched();
            Ok((running, touched, false))
        } else {
            #[cfg(test)]
            crate::settle::switch::count(|counts| counts.running_counts_from_whole += 1);
            // Noting starts before the count, so nothing written after it is
            // missed.
            self.undo.track();
            self.undo.note_whole_count();
            RunningBytes::new(self).map(|running| (Box::new(running), Touched::all(self), true))
        };
        // A unit test may make the count fail where the copy counts.
        #[cfg(test)]
        let counted = counted.and_then(|counted| {
            if crate::settle::switch::fail_count() {
                Err(ResourceError::InvalidDefinition(
                    "the running count was failed by a unit test".to_owned(),
                ))
            } else {
                Ok(counted)
            }
        });
        let total = counted.and_then(|(mut running, touched, all)| {
            let total = running.refresh(self, touched, all)?;
            self.undo.running = Some(running);
            Ok(total)
        });
        if let Err(error) = &total {
            // A count that fails where the split copy counts differs from
            // it: the end of the boundary reports that, as for a count
            // dropped in the middle of it (review r1, N1).
            if self.undo.dropped_count_mismatch.is_none()
                && self.encoded_root_bytes_by_copy().is_ok()
            {
                self.undo.dropped_count_mismatch = Some(format!(
                    "G-144: the running byte count failed ({error}) where the encoded root counts"
                ));
            }
        }
        total
    }

    /// `<CMD-4>`: compares the running count, when the root keeps one, with
    /// the split copy's count, once per boundary after the end validation
    /// (or without one, when the boundary changed nothing), in every build.
    /// A difference is an error, which fails the fast attempt: the boundary
    /// settles again on the fallback, which records it.
    pub(crate) fn compare_running_root_bytes(&mut self) -> Result<(), ResourceError> {
        // A difference found when a count was dropped earlier in the
        // boundary comes first (review r1, N1).
        if let Some(dropped) = &self.undo.dropped_count_mismatch {
            return Err(ResourceError::InvalidDefinition(dropped.clone()));
        }
        if self.undo.running.is_none() {
            return Ok(());
        }
        let running = self.running_root_bytes()?;
        // A unit test may shift the count by a byte, to see the fallback.
        #[cfg(test)]
        let running = running + usize::from(crate::settle::switch::running_bytes_shifted());
        let reference = self.encoded_root_bytes_by_copy()?;
        if running != reference {
            return Err(ResourceError::InvalidDefinition(format!(
                "G-144: the running byte count ({running}) differs from the encoded root's ({reference})"
            )));
        }
        Ok(())
    }

    /// Requires the running count to equal the split copy's (debug builds,
    /// after every operation of the fast path): both counts, or both
    /// errors.
    #[cfg(any(debug_assertions, test))]
    pub(crate) fn assert_running_root_bytes(&mut self) {
        let running = self.running_root_bytes();
        let reference = self.encoded_root_bytes_by_copy();
        match (&running, &reference) {
            (Ok(running), Ok(reference)) => assert_eq!(
                running, reference,
                "G-144: the running byte count differs from the split copy's"
            ),
            (Err(_), Err(_)) => {}
            _ => panic!(
                "G-144: the running byte count gave {running:?}, the split copy {reference:?}"
            ),
        }
    }
}
