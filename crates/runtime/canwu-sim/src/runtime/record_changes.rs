//! Which domain records of a kind changed since a boundary (gap G-129).
//!
//! A boundary system that waits on another plugin's records would otherwise
//! re-read them every boundary, because only the host reads a boundary's
//! [`crate::BoundaryRecord::record_changes`], and a seal removes them. The
//! run therefore keeps a per-kind index of the domain-record changes of its
//! latest [`crate::RunConfiguration::record_change_window`] settled
//! boundaries (zero, no index, by default), for the kinds some registered
//! boundary system declares a change read of
//! ([`crate::BoundarySystemContract::record_change_reads`]). Changes to every
//! other kind cost nothing.
//!
//! The index is derived: a pure function of the committed boundary journal,
//! the run configuration, and the persisted plugin descriptors. It is updated
//! at boundary commit and rolled back with a failed boundary (it lives in the
//! scheduler, which the boundary transaction checkpoint captures), kept
//! across a seal and a release, shared by a fork, rebuilt from the full
//! journal on a snapshot restore (and so on a checkpoint-and-journal or paged
//! restore), and carried by the continuation checkpoint, whose restore checks
//! it against the restored record store and its provenance index. Snapshot,
//! commitment, checkpoint-hash, and paged formats do not hold it.

use super::{
    BoundaryId, CanwuError, DomainRecordChange, DomainRecordKind, DomainRecordOperation,
    DomainRecordRef, DomainRecordVersionSource, ErrorCode, RuntimeEvidence, Simulation,
};
use canwu_core::collections::PersistentOrdMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::Arc;

/// The most boundaries a run may index domain-record changes for:
/// [`crate::RunConfiguration::record_change_window`].
pub const MAX_RECORD_CHANGE_WINDOW: u32 = 4_096;

/// What a boundary did to a domain record, as the change index reports it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainRecordChangeKind {
    /// The record's first version ([`DomainRecordOperation::Created`]).
    Created,
    /// A new active version ([`DomainRecordOperation::Updated`]).
    Updated,
    /// The record left the active set: it was retired
    /// ([`DomainRecordOperation::Retired`]) or deleted
    /// ([`DomainRecordOperation::Deleted`]). A record retired and later
    /// deleted reads `Retired` twice, at consecutive versions; the record's
    /// lifecycle tells which is which. A dropped deletion marker is not a
    /// change and reads nothing. In a watermarked kind
    /// ([`DomainRecordIdentityReuse::Watermarked`](super::DomainRecordIdentityReuse::Watermarked)),
    /// a record whose entries end in `Retired` and that the store no longer
    /// holds was deleted and its marker dropped.
    Retired,
}

impl DomainRecordChangeKind {
    const fn of(operation: DomainRecordOperation) -> Self {
        match operation {
            DomainRecordOperation::Created => Self::Created,
            DomainRecordOperation::Updated => Self::Updated,
            DomainRecordOperation::Retired | DomainRecordOperation::Deleted => Self::Retired,
        }
    }
}

/// Where a page of domain-record changes ends: the boundary and the
/// position, in that boundary's `record_changes`, of its last change.
/// Exclusive when passed back as `after`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct DomainRecordChangeCursor {
    pub boundary: BoundaryId,
    pub change_index: u64,
}

/// One domain-record change in the run's change index: the boundary that
/// committed it, its position in that boundary's `record_changes` (as in
/// [`crate::DomainRecordVersionSource::BoundaryChange`]), the record, the
/// version the change made, and what the change did.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct DomainRecordChangeEntry {
    pub boundary: BoundaryId,
    pub change_index: u64,
    pub record: DomainRecordRef,
    pub version: u64,
    pub change: DomainRecordChangeKind,
}

impl DomainRecordChangeEntry {
    /// The cursor that continues a page after this change.
    #[must_use]
    pub const fn cursor(&self) -> DomainRecordChangeCursor {
        DomainRecordChangeCursor {
            boundary: self.boundary,
            change_index: self.change_index,
        }
    }

    fn of(boundary: BoundaryId, change_index: u64, change: &DomainRecordChange) -> Self {
        Self {
            boundary,
            change_index,
            record: change.current.reference.clone(),
            version: change.current.version,
            change: DomainRecordChangeKind::of(change.operation),
        }
    }

    const fn key(&self) -> ChangeKey {
        (self.boundary, self.change_index)
    }
}

/// One page of [`crate::SimulationView::domain_record_changes_of_kind`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DomainRecordChangePage {
    pub kind: DomainRecordKind,
    pub since: BoundaryId,
    /// The latest settled boundary the read covers. Once `next` is `None`,
    /// the reader has every change of the kind through it, and `through` is
    /// its next `since`.
    pub through: BoundaryId,
    /// The changes, in boundary and position order.
    pub changes: Vec<DomainRecordChangeEntry>,
    /// The cursor of the next page when more changes follow; `None` when the
    /// page reaches `through`.
    pub next: Option<DomainRecordChangeCursor>,
}

/// The answer of [`crate::SimulationView::domain_record_kinds_changed`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DomainRecordKindsChanged {
    pub since: BoundaryId,
    /// The latest settled boundary the answer covers: the reader's next
    /// `since`.
    pub through: BoundaryId,
    /// The changed kinds, in kind order.
    pub kinds: Vec<DomainRecordKind>,
}

/// A change's place in the run: its boundary, then its position there.
type ChangeKey = (BoundaryId, u64);

/// The changes of one kind in the window, in boundary and position order.
type KindChanges = PersistentOrdMap<ChangeKey, Arc<DomainRecordChangeEntry>>;

/// The run's per-kind index of the domain-record changes of its latest
/// settled boundaries. Persistent maps, so the boundary transaction
/// checkpoint and a fork copy it in constant time.
#[derive(Clone, Default)]
pub(super) struct RecordChangeIndex {
    /// Each indexed kind with a change in the window; a kind without one
    /// has no entry, so a read of it answers from this map alone.
    kinds: PersistentOrdMap<DomainRecordKind, KindChanges>,
}

impl RecordChangeIndex {
    /// Adds the changes `boundary` committed to the kinds in `indexed`, and
    /// drops those of boundaries `window` or more before it. O(indexed
    /// changes) to add and O(indexed kinds + expired changes) to prune, each
    /// a logarithmic map operation. A zero window or an empty `indexed` set
    /// keeps nothing.
    pub(super) fn record_boundary(
        &mut self,
        boundary: BoundaryId,
        changes: &[DomainRecordChange],
        window: u32,
        indexed: &BTreeSet<DomainRecordKind>,
    ) {
        if window == 0 || indexed.is_empty() {
            return;
        }
        for (position, change) in (0_u64..).zip(changes) {
            if indexed.contains(&change.current.reference.kind) {
                self.insert(DomainRecordChangeEntry::of(boundary, position, change));
            }
        }
        self.prune(boundary.get().saturating_sub(u64::from(window)));
    }

    fn insert(&mut self, entry: DomainRecordChangeEntry) {
        let key = entry.key();
        let entry = Arc::new(entry);
        if let Some(changes) = self.kinds.get_mut(&entry.record.kind) {
            changes.insert(key, entry);
        } else {
            self.kinds.insert(
                entry.record.kind.clone(),
                PersistentOrdMap::unit(key, entry),
            );
        }
    }

    /// Drops the changes of every boundary at or before `floor`, and a kind
    /// left with none.
    fn prune(&mut self, floor: u64) {
        let expiring = self
            .kinds
            .iter()
            .filter(|(_, changes)| {
                changes
                    .get_min()
                    .is_some_and(|((boundary, _), _)| boundary.get() <= floor)
            })
            .map(|(kind, _)| kind.clone())
            .collect::<Vec<_>>();
        for kind in expiring {
            let Some(changes) = self.kinds.get_mut(&kind) else {
                continue;
            };
            while let Some(key) = changes
                .get_min()
                .map(|(key, _)| *key)
                .filter(|(boundary, _)| boundary.get() <= floor)
            {
                changes.remove(&key);
            }
            if changes.is_empty() {
                self.kinds.remove(&kind);
            }
        }
    }

    /// Up to `limit` changes of `kind` after `lower`, in boundary and
    /// position order, whether more follow, and how many index entries the
    /// walk visited. A kind with no change after `lower` visits none: it has
    /// no entry, or its latest change is at or before `lower`. The read
    /// never touches the record store.
    pub(super) fn changes_of_kind_after(
        &self,
        kind: &DomainRecordKind,
        lower: ChangeKey,
        limit: usize,
    ) -> (Vec<DomainRecordChangeEntry>, bool, usize) {
        let Some(changes) = self.kinds.get(kind) else {
            return (Vec::new(), false, 0);
        };
        if changes.get_max().is_none_or(|(last, _)| *last <= lower) {
            return (Vec::new(), false, 0);
        }
        let mut visited = 0_usize;
        let mut page = changes
            .range((Excluded(lower), Unbounded))
            .inspect(|_| visited += 1)
            .take(limit.saturating_add(1))
            .map(|(_, entry)| entry.as_ref().clone())
            .collect::<Vec<_>>();
        let more = page.len() > limit;
        page.truncate(limit);
        (page, more, visited)
    }

    /// The kinds with a change after `since`, in kind order. O(indexed
    /// kinds).
    pub(super) fn kinds_changed_after(
        &self,
        since: BoundaryId,
    ) -> impl Iterator<Item = &DomainRecordKind> + '_ {
        self.kinds
            .iter()
            .filter(move |(_, changes)| {
                changes
                    .get_max()
                    .is_some_and(|((boundary, _), _)| *boundary > since)
            })
            .map(|(kind, _)| kind)
    }

    /// Whether the index holds any change of `kind` (for in-crate tests).
    #[cfg(test)]
    pub(super) fn holds_kind(&self, kind: &DomainRecordKind) -> bool {
        self.kinds.contains_key(kind)
    }

    /// Every indexed change in boundary and position order, as the
    /// continuation checkpoint writes it.
    pub(super) fn entries(&self) -> Vec<DomainRecordChangeEntry> {
        let mut entries = self
            .kinds
            .values()
            .flat_map(|changes| changes.values().map(|entry| entry.as_ref().clone()))
            .collect::<Vec<_>>();
        entries.sort_by_key(DomainRecordChangeEntry::key);
        entries
    }

    /// The index a continuation checkpoint carries. Its restore checks the
    /// form ([`Simulation::check_record_change_index_form`]) and that the
    /// index writes back exactly as read.
    pub(super) fn from_entries(entries: Vec<DomainRecordChangeEntry>) -> Self {
        let mut index = Self::default();
        for entry in entries {
            index.insert(entry);
        }
        index
    }

    /// Rebuilds the index from a fully retained boundary journal.
    pub(super) fn rebuild(
        evidence: &RuntimeEvidence,
        window: u32,
        indexed: &BTreeSet<DomainRecordKind>,
    ) -> Self {
        let mut index = Self::default();
        let Some(last) = evidence.boundaries.last() else {
            return index;
        };
        if window == 0 || indexed.is_empty() {
            return index;
        }
        let floor = last.id.get().saturating_sub(u64::from(window));
        let first = evidence
            .boundaries
            .partition_point(|record| record.id.get() <= floor);
        for record in &evidence.boundaries[first..] {
            index.record_boundary(record.id, &record.record_changes, window, indexed);
        }
        index
    }
}

/// Whether a read since `since` can be answered whole when `latest` is the
/// latest settled boundary and the run indexes `window` boundaries.
pub(super) fn check_since(since: BoundaryId, latest: u64, window: u32) -> Result<(), CanwuError> {
    if since.get() > latest {
        return Err(CanwuError::new(
            ErrorCode::ValueOutOfRange,
            format!(
                "domain-record changes since boundary {since} were asked for, after the latest settled boundary {latest}"
            ),
        ));
    }
    if since.get() < latest.saturating_sub(u64::from(window)) {
        return Err(CanwuError::new(
            ErrorCode::RecordChangeWindowExceeded,
            format!(
                "domain-record changes since boundary {since} are older than the run's record change window of {window} boundaries before boundary {latest}"
            ),
        ));
    }
    Ok(())
}

impl Simulation {
    /// The form of a restored change index:
    ///
    /// - entries strictly in boundary and position order, each within the
    ///   window of the latest boundary and of a kind some registered system
    ///   declares a change read of;
    /// - each record's entries a run of consecutive versions that only a
    ///   first entry may start with a creation (at version 1), and in which
    ///   only a retirement (the deletion) follows a retirement, as the
    ///   record's last entry;
    /// - each record's latest entry the version the record store holds, with
    ///   a matching lifecycle, established by exactly that boundary change in
    ///   the provenance index; a record whose entries end in two retirements
    ///   deleted in the store, and a deleted record with two or more entries
    ///   ending in two retirements;
    /// - a record of a watermarked kind that the store no longer holds, whose
    ///   entries end in its deletion and whose id is below the kind's
    ///   watermark;
    /// - every record whose current version a boundary in the window
    ///   established, of an indexed kind, has that change as its latest
    ///   entry.
    ///
    /// What it cannot check without history: that the earliest in-window
    /// change of a record that changed again later was not left out, or the
    /// kind of a non-latest change other than the retirement before a
    /// deletion.
    pub(super) fn check_record_change_index_form(&self) -> Result<(), CanwuError> {
        let invalid = |message: &str| CanwuError::new(ErrorCode::InvalidSnapshot, message);
        let window = self.state.metadata.run_configuration.record_change_window();
        let indexed = &self.plugins.record_change_kinds;
        let latest = self.state.counters.next_boundary_id.saturating_sub(1);
        let floor = latest.saturating_sub(u64::from(window));
        let entries = self.state.scheduler.record_changes.entries();
        let mut previous_key = None;
        // Each record's latest entry, its entry count, and whether the
        // latest is a deletion (a retirement after a retirement).
        let mut last = BTreeMap::<&DomainRecordRef, (&DomainRecordChangeEntry, usize, bool)>::new();
        for entry in &entries {
            if previous_key.is_some_and(|previous| previous >= entry.key()) {
                return Err(invalid(
                    "continuation record change index repeats a boundary change",
                ));
            }
            previous_key = Some(entry.key());
            if entry.boundary.get() <= floor
                || entry.boundary.get() > latest
                || !indexed.contains(&entry.record.kind)
            {
                return Err(invalid(
                    "continuation record change index holds a change outside the window or of an unindexed kind",
                ));
            }
            let previous = last.get(&entry.record).copied();
            let follows = match (previous, entry.change) {
                (None, DomainRecordChangeKind::Created) => entry.version == 1,
                (None, DomainRecordChangeKind::Updated | DomainRecordChangeKind::Retired) => {
                    entry.version >= 2
                }
                (Some(_), DomainRecordChangeKind::Created) | (Some((_, _, true)), _) => false,
                (Some((previous, _, false)), DomainRecordChangeKind::Updated) => {
                    previous.change != DomainRecordChangeKind::Retired
                        && previous.version.checked_add(1) == Some(entry.version)
                }
                (Some((previous, _, false)), DomainRecordChangeKind::Retired) => {
                    previous.version.checked_add(1) == Some(entry.version)
                }
            };
            if !follows {
                return Err(invalid(
                    "continuation record change index skips or reorders a record's versions",
                ));
            }
            let deletion = previous
                .is_some_and(|(previous, _, _)| previous.change == DomainRecordChangeKind::Retired);
            let count = previous.map_or(1, |(_, count, _)| count + 1);
            last.insert(&entry.record, (entry, count, deletion));
        }
        let versions = &self.state.metadata.current_domain_record_versions;
        for (record, &(entry, count, deletion)) in &last {
            let Some(current) = self.state.current.domain_records.get(record) else {
                // G-137: a watermarked kind drops a deleted record's marker from
                // the store and the current-version index together; the
                // record's in-window entries stay and end in its deletion.
                if entry.change == DomainRecordChangeKind::Retired
                    && (deletion || count == 1)
                    && versions.get(*record).is_none()
                    && super::records::released_domain_record_identity(
                        &self.state.current.domain_records,
                        &self.plugins.record_schemas,
                        record,
                    )
                {
                    continue;
                }
                return Err(invalid(
                    "continuation record change index names a record the store does not hold",
                ));
            };
            let lifecycle_matches = match entry.change {
                DomainRecordChangeKind::Created | DomainRecordChangeKind::Updated => {
                    current.is_active()
                }
                DomainRecordChangeKind::Retired => !current.is_active(),
            };
            let established = versions
                .get(*record)
                .map(|current| &current.version.established_by);
            let deletion_matches = if current.is_deleted() {
                deletion || count == 1
            } else {
                !deletion
            };
            if current.version != entry.version
                || !lifecycle_matches
                || !deletion_matches
                || established
                    != Some(&DomainRecordVersionSource::BoundaryChange {
                        boundary: entry.boundary,
                        change_index: entry.change_index,
                    })
            {
                return Err(invalid(
                    "continuation record change index disagrees with the record store",
                ));
            }
        }
        for (record, current) in versions {
            let DomainRecordVersionSource::BoundaryChange {
                boundary,
                change_index,
            } = current.version.established_by
            else {
                continue;
            };
            if boundary.get() > floor
                && indexed.contains(&record.kind)
                && last.get(record.as_ref()).map(|(entry, _, _)| entry.key())
                    != Some((boundary, change_index))
            {
                return Err(invalid(
                    "continuation record change index leaves out a record's latest change",
                ));
            }
        }
        Ok(())
    }
}
