//! The resource archive horizon (G-140, G-138 step B): the dated line, the
//! host-chosen cut, the carry of pinned records, the filter that keeps the
//! duplicate checks of the records that left, and the host reads, restore
//! check and sweep floor around them.

use crate::filter::{FilterEntry, FilterPages};
use crate::{
    ResourceArchiveLookupEntryV1, ResourceArchiveMaintenanceDispositionV1,
    ResourceArchiveMaintenanceReceiptV1, ResourceArchiveRetentionHandleV1,
    ResourceArchiveRetentionPhaseV1, ResourceArchiveStore, ResourceError, ResourceState,
    ResourceTerminalArchivePayloadV1, ResourceTerminalArchiveRecordV1, ResourceTerminalRecordKeyV1,
};
use canwu_api::{
    ArchivePinHolder, ArchiveSweepFloorV1, ArchiveSweepHandle, ArchiveSweepHandlePhase, CanwuError,
    ErrorCode, SimDuration, SimTime,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// The archive name the resource plugin owns in the kernel's pin hook
/// (`<plugin>/<suffix>`). Participants name it through this constant.
pub const RESOURCE_ARCHIVE_PIN_ARCHIVE: &str = "canwu-resource/archive";
/// The resource archive's key in [`ArchiveSweepFloorV1`]. Its own literal,
/// not defined through [`RESOURCE_ARCHIVE_PIN_ARCHIVE`]: **once G-140
/// ships this key never changes.** The floor record is not versioned, so a
/// renamed key would read as base 1 from an existing floor and pass a save
/// whose commits were swept.
pub const RESOURCE_ARCHIVE_FLOOR_KEY: &str = "canwu-resource/archive";
/// Carried records one horizon step may hold, outside the
/// [`crate::MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS`] room of its selection.
pub const MAX_RESOURCE_ARCHIVE_CARRY_RECORDS: usize = 16_384;
/// Stale index entries one horizon step may prune.
pub const MAX_RESOURCE_ARCHIVE_PRUNE_KEYS: usize = 16_384;
/// The least a byte limit of [`ResourceArchiveStepBudgetV1`] may be.
pub const MIN_RESOURCE_ARCHIVE_STEP_BYTES: u64 = 1024 * 1024;
/// Bytes of the path above a pruned leaf, in a step's budget.
const LOOKUP_PATH_BYTES_PER_LEAF: u64 = 700;

/// The archive horizon limit of a resource root (G-140).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveHorizonLimitsV1 {
    /// `H`: how old a commit must be before an advance may draw its line
    /// past it. Positive.
    pub min_age: SimDuration,
}

impl ResourceArchiveHorizonLimitsV1 {
    /// Refuses a minimum age that is not positive.
    pub fn validate(self) -> Result<(), ResourceError> {
        if self.min_age <= SimDuration::ZERO {
            return Err(ResourceError::LimitExceeded(
                "resource archive horizon minimum age must be positive".to_owned(),
            ));
        }
        Ok(())
    }
}

/// One applied archive commit, as the horizon names it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveCommitPointV1 {
    /// The archive head revision the commit made.
    pub revision: u64,
    /// The sequence of its maintenance receipt.
    pub receipt_sequence: u64,
    /// The index directory root the commit wrote.
    pub directory_root: String,
    /// Records the selections of every commit before it archived.
    pub behind_record_count: u64,
}

/// The refusal line: admission refuses a new holding of a record behind it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveLineV1 {
    /// The commit the line is drawn at; every commit up to it is behind.
    pub point: ResourceArchiveCommitPointV1,
    /// Every commit behind the line was stamped before this instant.
    pub before: SimTime,
}

/// A position in source order: a record's commit revision, blob, and
/// ordinal. `{ revision, "", 0 }` is the first position of a revision.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ResourceArchiveSourcePositionV1 {
    /// The archive head revision of the commit that wrote the record.
    pub revision: u64,
    /// The record's blob in that commit; empty before its first blob.
    pub blob_id: String,
    /// The record's place in its blob.
    pub ordinal: u32,
}

impl ResourceArchiveSourcePositionV1 {
    /// The first position of `revision`, before any of its records.
    #[must_use]
    pub fn first_of(revision: u64) -> Self {
        Self {
            revision,
            blob_id: String::new(),
            ordinal: 0,
        }
    }
}

/// An advance opened and not yet closed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveAdvanceV1 {
    /// The target cut; `None` is the "nothing" cut, read as revision 1 with
    /// no record behind it (review r8, S39).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<ResourceArchiveCommitPointV1>,
    /// Horizon steps applied in the advance.
    pub chunks: u32,
    /// The source position of the next leaving record the build has not
    /// entered into the staged filter.
    pub build_cursor: ResourceArchiveSourcePositionV1,
    /// The staged filter: the filter in force when the advance opened, plus
    /// what the build entered. No lookup reads it until the close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_filter_root: Option<String>,
    /// Keys in the staged filter.
    pub staged_filter_count: u64,
    /// The kept carry set (CM Design's ruling on the carry set, (a)): every
    /// pinned key, placed against the index. A step takes its chunk from
    /// it without reading every pin's entry.
    #[serde(default, skip_serializing_if = "ResourceArchiveCarryV1::is_empty")]
    pub carry: ResourceArchiveCarryV1,
}

/// The kept carry set of an open advance (G-140, CM Design's ruling on the
/// carry set, (a)): every key the resource archive's pins name, placed
/// against the head's index for the advance's range, `[cut in force,
/// target)`, as the resource plugin last reconciled it with the pins.
///
/// The three sets are disjoint and together hold the pinned keys.
///
/// It is kept so that a horizon step takes its chunk from
/// [`Self::leaving`] instead of looking up every pin's entry:
///
/// - The advance opens with it empty.
/// - The resource plugin reconciles it with the pins the kernel collects
///   while the advance is open: in its report phase (an event-driven
///   system, so in every boundary with admitted ingress or events), and at
///   the step that closes the advance.
///   - A key no pin names any more leaves it.
///   - A key not in it is looked up once and placed.
///   - A key it already holds is not looked up again.
/// - A commit moves what it carries or archives to [`Self::staying`]: its
///   new entry is past the target.
///
/// No other change of the index moves a placed key. The range is fixed while
/// the advance is open, and a prune removes only entries behind the cut in
/// force. So the kept set always places its keys as the index does;
/// [`check_resource_archive_restore`] recomputes it once at load from every
/// pin it holds and refuses a save whose kept set differs.
///
/// Its keys are the run's pins after every boundary in which the report
/// phase reconciles them ([`recompute_resource_archive_carry`] from the
/// run's pins then equals it): every boundary with admitted ingress or
/// events, the boundary of every horizon step among them. A participant
/// whose own scheduled system changes its pins in a boundary with neither
/// is reconciled at the next such boundary, and always at the close; a
/// participant that fails to give its pins leaves the kept set as it was.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveCarryV1 {
    /// Pinned keys whose live index entry lies in the advance's range,
    /// with that entry: the advance carries each before it closes. Taken
    /// in source order (revision, blob, ordinal).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub leaving: BTreeMap<String, ResourceArchiveLookupEntryV1>,
    /// Pinned keys whose live entry is at or past the target: they stay in
    /// the window.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub staying: BTreeSet<String>,
    /// Pinned keys with no live entry: held hot, or dangling.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unresolved: BTreeSet<String>,
}

impl ResourceArchiveCarryV1 {
    /// Whether no pinned key is placed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.leaving.is_empty() && self.staying.is_empty() && self.unresolved.is_empty()
    }
}

impl ResourceArchiveAdvanceV1 {
    /// The target cut's revision (1 for the "nothing" cut).
    #[must_use]
    pub fn cut_revision(&self) -> u64 {
        self.cut.as_ref().map_or(1, |point| point.revision)
    }
}

/// A prune pass open since the last close that moved the cut.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchivePruneV1 {
    /// Entries with `r` below this are stale.
    pub cut_revision: u64,
    /// The last key digest the pass has passed; `None` at its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Entries removed so far in this pass.
    pub pruned: u64,
}

/// The archive horizon's state in the live root (G-140). Constant in size,
/// but for an open advance's kept carry set, which places every pinned key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveHorizonStateV1 {
    /// The date of the first commit applied under the limit. A receipt
    /// without `applied_at` is dated here.
    pub dated_from: SimTime,
    /// The refusal line in force; `None` before the first advance opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<ResourceArchiveLineV1>,
    /// Records behind the cut have left the window. `None` until a close
    /// moves it past revision 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<ResourceArchiveCommitPointV1>,
    /// The advance open, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advance: Option<ResourceArchiveAdvanceV1>,
    /// The filter in force; `None` while it is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_root: Option<String>,
    /// Keys in the filter in force.
    pub filter_count: u64,
    /// `F`: the first commit applied under the limit. An index entry without
    /// `r` reads as `F − 1` everywhere.
    pub first_limited_revision: u64,
    /// The prune pass open since the last close that moved the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prune: Option<ResourceArchivePruneV1>,
}

impl ResourceArchiveHorizonStateV1 {
    /// The cut in force (1 when nothing is cut).
    #[must_use]
    pub fn cut_revision(&self) -> u64 {
        self.cut.as_ref().map_or(1, |point| point.revision)
    }

    /// The line's revision, or 0 before the first advance.
    #[must_use]
    pub fn line_revision(&self) -> u64 {
        self.line.as_ref().map_or(0, |line| line.point.revision)
    }

    /// The revision an index entry stands for: its `r`, or `F − 1` for an
    /// entry written before the limit (review r8, B15). A reading, never
    /// written.
    #[must_use]
    pub fn entry_revision(&self, r: Option<u64>) -> u64 {
        r.unwrap_or_else(|| self.first_limited_revision.saturating_sub(1))
    }

    /// Whether an index entry is behind the cut in force: absent to every
    /// lookup.
    #[must_use]
    pub fn is_stale(&self, r: Option<u64>) -> bool {
        self.cut.is_some() && self.entry_revision(r) < self.cut_revision()
    }
}

/// The opening of an advance, as its first step names it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveHorizonOpenV1 {
    /// The instant the line is drawn before: every commit behind it was
    /// stamped earlier.
    pub before: SimTime,
    /// The revision of the commit the line is drawn at.
    pub line_revision: u64,
    /// The maintenance receipt sequence of that commit.
    pub line_receipt_sequence: u64,
    /// `None` when the line is revision 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_previous_receipt_sequence: Option<u64>,
    /// The advance's target cut revision.
    pub cut_revision: u64,
    /// `None` for the "nothing" cut (revision 1; review r8, S39).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_receipt_sequence: Option<u64>,
}

/// The filter build of one horizon step.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveFilterBuildV1 {
    /// Must equal the advance's build cursor.
    pub from: ResourceArchiveSourcePositionV1,
    /// The new cursor; the target cut's first position when the build is
    /// done.
    pub to: ResourceArchiveSourcePositionV1,
    /// The staged filter root after this step (`None` while it is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_root: Option<String>,
    /// Keys in the staged filter after this step.
    pub staged_count: u64,
}

/// The part of the key space one horizon step's prune walked.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchivePruneWalkV1 {
    /// The pass's cursor when the step was prepared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The last key passed, or `None` when the walk reached the end of the
    /// key space and the pass ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// A horizon step's extension of an archive commit.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveHorizonCommitV1 {
    /// Present on the opening step only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<ResourceArchiveHorizonOpenV1>,
    /// This step's filter build, if it took one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<ResourceArchiveFilterBuildV1>,
    /// The stale index entries this step removes (key digests, sorted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pruned: Vec<String>,
    /// The part of the key space this step's prune walked, if it pruned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prune_walk: Option<ResourceArchivePruneWalkV1>,
    /// The cut moves to the advance's target with this step.
    #[serde(default)]
    pub closes: bool,
}

/// The horizon a directory was written under: the values in force after
/// its commit.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveDirectoryHorizonV1 {
    /// The refusal line in force after the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<ResourceArchiveLineV1>,
    /// The cut in force after the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<ResourceArchiveCommitPointV1>,
    /// The filter in force after the commit; `None` while it is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_root: Option<String>,
    /// Keys in that filter.
    pub filter_count: u64,
    /// The staged filter of an advance still open after the commit, so that
    /// marking keeps a queued step's staged pages. Omitted while absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_filter_root: Option<String>,
}

/// The carried copies a horizon step's directory lists, apart from its
/// selection's blobs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveCarriedV1 {
    /// Records the carried copies hold.
    pub record_count: u64,
    /// At most [`crate::MAX_RESOURCE_ARCHIVE_COMMIT_PAGES`] blobs.
    pub blobs: Vec<String>,
}

/// Why a horizon step that met its own root was refused: the step is
/// recorded as a stale commit with this in its receipt, never a failed
/// boundary.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "refusal", rename_all = "snake_case")]
pub enum ResourceArchiveHorizonRefusalV1 {
    /// A pin's key is in the pre-commit index between the cut in force and
    /// the target cut, and the closing step does not carry it.
    PinNotCarried {
        key: String,
        holder: ArchivePinHolder,
    },
    /// A carried key's pre-commit entry is not between the cut in force and
    /// the target cut.
    CarriedNotBehindCut {
        key: ResourceTerminalRecordKeyV1,
    },
    /// A pin participant failed while the closing step collected pins.
    PinsUnavailable {
        plugin: String,
        code: String,
    },
    AdvanceMisplaced,
    LineNotAged,
    LineNotForward,
    LineMisplaced,
    CutMisplaced,
    /// A retention handle or a stale receipt is open.
    HandleOpen,
    BuildMisplaced,
    BuildIncomplete,
    PrunedNotStale {
        key: String,
    },
    PruneMisplaced,
    PruneExceedsCommit,
}

/// A host's budget for each horizon step: host choices, never state. The
/// apply checks the room (16,384 carried records, 64 carried blobs), never
/// the budget.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceArchiveStepBudgetV1 {
    /// Carried records a step; `1..=16,384`.
    pub max_records: u32,
    /// Target for charged store reads, in bytes. Use `None` for no limit,
    /// or at least 1 MiB. After selection, pruning may read unchanged sibling
    /// pages to check whether pages can collapse. These reads are outside the
    /// charge, and the enqueue check may repeat them.
    ///
    /// The charge covers two kinds of reads (G-140 hardening H1, CM Design,
    /// 2026-12-18):
    /// - all reads to select units, counted exactly: the opening's line
    ///   search and pin lookups, source and leaving blobs, the commit
    ///   directories a build walks, lookup leaves, every selected or
    ///   carried key's lookup path, and the filter pages a build's inserts
    ///   read (code review r2, m1 and m2);
    /// - the read-back: the objects
    ///   [`crate::PreparedResourceArchiveBatchV1::store_and_verify`] loads
    ///   again after storing them (the new directory, its blobs, membership
    ///   and temporal pages, the carried blobs, the new lookup pages on the
    ///   paths of the keys the step archives or carries, and every new
    ///   filter page). Each unit is charged its share as it is taken, at the
    ///   encoded size of the objects it adds, computed from the index pages
    ///   the prepare read. A key's share can be negative: one that splits
    ///   a leaf already holding an added key leaves the split pages without
    ///   one out of the read-back. A carry unit's read-back is charged with
    ///   its blob and paths, so the read limit never ends a chunk inside a
    ///   blob (S26). Three parts are known only once the step is assembled,
    ///   and are charged at an upper bound while units are chosen, then at
    ///   their exact size: the directory; the previous receipt's place in
    ///   the selection (charged at the widest ordinal); and on a step that
    ///   prunes, the lookup pages of the read-back (a prune changes the
    ///   pages above the keys a step adds; each added key holds one largest
    ///   leaf in reserve). So the exact charge never exceeds what the units
    ///   were chosen against.
    ///
    /// The charge may pass this limit in two ways (CM Design ruling,
    /// G-140 run 4 point 3, (a), 2026-12-11):
    /// - by the unit it must take to make progress (the progress rule);
    /// - by the one unit it turns down. The step charges the reads it made
    ///   to size that unit, leaves it for the next step, and stops selecting
    ///   units. In this case the excess charge is at most that unit's
    ///   sizing reads. The declined unit can be one of:
    ///   - a carry unit: a source blob, then its keys' lookup paths up to
    ///     the one that did not fit, or all of them when the unit's
    ///     read-back does not fit;
    ///   - a leaving record of the build: the commit directories the walk
    ///     reads first (on the step's first record, or when no record is
    ///     left), its blob unless already read, and the filter pages its
    ///     key's insert reads;
    ///   - a prune leaf: the lookup leaf and the interior pages read to
    ///     reach it;
    ///   - a selected key: its lookup path.
    ///
    /// A source blob holds at most 256 records, so its read is bounded
    /// while records stay within
    /// [`crate::ResourceLimitsV1::MAX_HOT_RECORD_BYTES`] (64 KiB), which the
    /// engine does not enforce yet.
    pub max_read_bytes: Option<u64>,
    /// Store bytes a step's enqueue writes; `None`, or at least 1 MiB.
    ///
    /// Each unit is charged the encoded size of what it adds to the
    /// commit (G-140 hardening H2): its record in a blob (and, for a
    /// selected record, in a membership and a temporal page), the
    /// framing of each blob and page it opens, the rewrite of the lookup
    /// pages on its key's path (computed from the index pages the prepare
    /// read: each page's stored size, the entry the key adds, a new child
    /// or a split leaf), and the filter pages its key's insert changes;
    /// the directory is charged at an upper bound, then at its exact size
    /// once the step is assembled. A pruned leaf is charged its stored
    /// size and 700 bytes of the path above it, an estimate; on a step that
    /// prunes, the added keys' lookup rewrite is also priced on the index
    /// before the prune, so that step's whole write charge is an estimate,
    /// and it may pass this limit (CM Design's H-Q3).
    pub max_write_bytes: Option<u64>,
}

impl Default for ResourceArchiveStepBudgetV1 {
    fn default() -> Self {
        Self {
            max_records: 16_384,
            max_read_bytes: None,
            max_write_bytes: None,
        }
    }
}

impl ResourceArchiveStepBudgetV1 {
    /// The budget CM Design suggests: 1,024 records, 8 MiB read, 2 MiB
    /// written. The design's target for a step at this budget is about
    /// 90-100 ms on the caller's thread (§13); that figure is an estimate
    /// from §5's per-byte costs, not a measurement of this build (test 26
    /// measures it). A step that takes a unit over the budget (see
    /// [`ResourceState::prepare_resource_archive_horizon`]) can take longer.
    #[must_use]
    pub const fn suggested() -> Self {
        Self {
            max_records: 1_024,
            max_read_bytes: Some(8 * 1024 * 1024),
            max_write_bytes: Some(2 * 1024 * 1024),
        }
    }

    /// Refuses a record limit of 0 or above the carry cap, and a byte limit
    /// below [`MIN_RESOURCE_ARCHIVE_STEP_BYTES`].
    pub fn validate(self) -> Result<(), ResourceError> {
        if self.max_records == 0
            || self.max_records as usize > MAX_RESOURCE_ARCHIVE_CARRY_RECORDS
            || self
                .max_read_bytes
                .is_some_and(|bytes| bytes < MIN_RESOURCE_ARCHIVE_STEP_BYTES)
            || self
                .max_write_bytes
                .is_some_and(|bytes| bytes < MIN_RESOURCE_ARCHIVE_STEP_BYTES)
        {
            return Err(ResourceError::LimitExceeded(
                "resource archive step budget is outside its bounds".to_owned(),
            ));
        }
        Ok(())
    }
}

/// A prepared horizon step's budget accounting, as the prepare made it
/// (G-140, CM Design's D4 and D2 (5)).
///
/// **Diagnostic only, not a host contract:** the benchmark harness prints
/// it beside what a step's enqueue really read and wrote. It may change or
/// go in any release.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct ResourceArchiveStepEstimateV1 {
    /// Exact store bytes read to select units, including sizing reads for
    /// the declined unit ([`Self::declined_read_bytes`]). This excludes
    /// unchanged sibling pages read after selection to check whether pages
    /// can collapse during pruning. The enqueue read-back is counted
    /// separately in [`Self::read_back_bytes`].
    pub read_bytes: u64,
    /// Store bytes the prepare charged as written (see
    /// [`ResourceArchiveStepBudgetV1::max_write_bytes`]): blobs, membership
    /// and temporal pages, the lookup rewrite on the paths of the keys the
    /// step adds, filter pages and the directory at their encoded sizes,
    /// pruned leaves by estimate.
    pub write_bytes: u64,
    /// Store bytes the prepare charged for the enqueue's read-back, against
    /// [`ResourceArchiveStepBudgetV1::max_read_bytes`] beside
    /// [`Self::read_bytes`] (G-140 hardening H1): the objects
    /// [`crate::PreparedResourceArchiveBatchV1::store_and_verify`] loads
    /// after storing them. Pruned leaves are not read back and charge
    /// nothing here.
    pub read_back_bytes: u64,
    /// Whether the step took a unit that did not fit what the budget had
    /// left (the progress rule: the first unit of each part is always
    /// taken).
    pub forced: bool,
    /// Of [`Self::read_bytes`], the bytes read to size the one unit the
    /// step turned down, 0 when it turned none down or had read it already
    /// (CM Design ruling, G-140 run 4 point 3, (a)).
    pub declined_read_bytes: u64,
    /// The kind of the unit turned down, `None` when the step turned none
    /// down.
    pub declined_unit: Option<ResourceArchiveDeclinedUnitV1>,
}

/// The kind of unit a horizon step turned down (CM Design ruling, G-140 run
/// 4 point 3, (a)), with what the step read to size it. A diagnostic of
/// [`ResourceArchiveStepEstimateV1`], never state; it may change or go in
/// any release.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ResourceArchiveDeclinedUnitV1 {
    /// A carry unit: its source blob, unless the step read it already, and
    /// the lookup paths of its keys up to the one that did not fit, or all
    /// of them when the unit's read-back (G-140 hardening H1) does not fit.
    /// The blob's bound (256 records) holds while records stay within
    /// [`crate::ResourceLimitsV1::MAX_HOT_RECORD_BYTES`] (64 KiB, not
    /// enforced by the engine yet).
    CarryBlob,
    /// A leaving record of the build: the commit directories the walk reads
    /// first (on the step's first record, or when no record is left), its
    /// blob unless already read, and the filter pages its key's insert
    /// reads. Commit directories are bounded in count, not yet in bytes
    /// (hardening item).
    LeavingRecord,
    /// A prune leaf: the lookup leaf and the interior pages read to reach
    /// it.
    PruneLeaf,
    /// A selected key: its lookup path.
    SelectedKey,
}

/// What a filter prefill did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceArchivePrefillReportV1 {
    /// Pages read through the handle's provider and checked.
    pub pages_read: u64,
    /// Decoded bytes inserted into the cache.
    pub bytes_cached: u64,
    /// Whether every page of the filter was read and checked; `false` when
    /// the cache's cap stopped the walk.
    pub complete: bool,
    /// Wall-clock time the prefill took; never state.
    pub elapsed: std::time::Duration,
}

/// The `BehindHorizon` payload of a resource archive lookup (G-140).
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ResourceArchiveBehindHorizonV1 {
    /// An `Outcome` or `Loss` key behind the cut: what the duplicate checks
    /// need. `request_digest` is the first 16 hex of an outcome's request
    /// digest (`None` for a loss); `applied` whether the outcome applied
    /// (`true` for a loss).
    Filtered {
        request_digest: Option<String>,
        applied: bool,
    },
    /// Another kind not in the window: archived behind the cut, or never.
    NotInWindow { cut_revision: u64 },
}

/// A resource archive lookup's answer: step A's generic answer with
/// resource's own behind payload. `Absent` is exact: no cut has applied, or
/// an `Outcome` or `Loss` key is in neither the window nor the filter.
pub type ResourceArchivedRecordV1<T> =
    canwu_api::ArchivedRecordV1<T, ResourceArchiveBehindHorizonV1>;

impl ResourceArchiveBehindHorizonV1 {
    /// Whether this answer holds `request_digest` (a full request digest),
    /// compared on its first 64 bits. Always `false` for `NotInWindow`.
    #[must_use]
    pub fn same_request(&self, request_digest: &str) -> bool {
        match self {
            Self::Filtered {
                request_digest: Some(kept),
                ..
            } => request_digest.get(..16) == Some(kept.as_str()),
            _ => false,
        }
    }
}

impl ResourceState {
    /// Checks the horizon state against the limits: absent without the
    /// limit, and self-consistent with it.
    pub(crate) fn validate_archive_horizon(&self) -> Result<(), ResourceError> {
        let Some(horizon) = &self.archive_horizon else {
            return Ok(());
        };
        let invalid = |what: &str| {
            Err(ResourceError::InvalidDefinition(format!(
                "resource archive horizon state {what}"
            )))
        };
        if self.limits.archive_horizon.is_none() {
            return invalid("exists without the horizon limit");
        }
        let head = self.archive_head.revision;
        if horizon.first_limited_revision == 0 || horizon.first_limited_revision > head {
            return invalid("names a first limited commit the head has not reached");
        }
        if horizon.line_revision() > head
            || horizon.cut_revision() > horizon.line_revision().max(1)
            || horizon.cut.as_ref().is_some_and(|cut| cut.revision <= 1)
            || horizon.advance.as_ref().is_some_and(|advance| {
                advance.cut_revision() < horizon.cut_revision()
                    || advance.cut_revision() > horizon.line_revision().max(1)
                    || advance.build_cursor
                        > ResourceArchiveSourcePositionV1::first_of(advance.cut_revision())
                    || advance.build_cursor.revision < horizon.cut_revision()
                    || advance.staged_filter_root.is_none() != (advance.staged_filter_count == 0)
            })
            || horizon.prune.as_ref().is_some_and(|prune| {
                prune.cut_revision != horizon.cut_revision() || horizon.cut.is_none()
            })
            || (horizon.filter_root.is_none() != (horizon.filter_count == 0))
        {
            return invalid("is inconsistent");
        }
        // A prune cursor is the last key digest a pass passed: anything else
        // is refused here, at restore, before a walk reads it (code review
        // r2, m3).
        if horizon
            .prune
            .as_ref()
            .and_then(|prune| prune.cursor.as_deref())
            .is_some_and(|cursor| !crate::is_lookup_digest(cursor))
        {
            return invalid("names a prune cursor that is no key digest");
        }
        if let Some(advance) = &horizon.advance {
            let carry = &advance.carry;
            let range = horizon.cut_revision()..advance.cut_revision();
            if carry.leaving.iter().any(|(key, entry)| {
                key != &entry.key_digest || !range.contains(&horizon.entry_revision(entry.r))
            }) {
                return invalid("carries a pinned entry outside its advance");
            }
            if carry
                .staying
                .iter()
                .any(|key| carry.leaving.contains_key(key) || carry.unresolved.contains(key))
                || carry
                    .unresolved
                    .iter()
                    .any(|key| carry.leaving.contains_key(key))
            {
                return invalid("places a pinned key twice");
            }
        }
        Ok(())
    }
}

/// `at − min_age`, the latest `before` a line may be drawn at; `None` when
/// it is before the epoch's range.
pub(crate) fn aged_before(at: SimTime, min_age: SimDuration) -> Option<SimTime> {
    at.as_minutes()
        .checked_sub(min_age.as_minutes())
        .map(SimTime::from_minutes)
}

/// The resource archive's pin key of a terminal record key: its 64-hex
/// lookup digest. A pin participant pins
/// [`RESOURCE_ARCHIVE_PIN_ARCHIVE`] keys with it.
pub fn resource_archive_pin_key(
    key: &ResourceTerminalRecordKeyV1,
) -> Result<String, ResourceError> {
    crate::resource_archive_lookup_key_digest(key)
}

/// [`RESOURCE_ARCHIVE_FLOOR_KEY`], the resource archive's key in
/// [`ArchiveSweepFloorV1`].
#[must_use]
pub fn resource_archive_floor_key() -> &'static str {
    RESOURCE_ARCHIVE_FLOOR_KEY
}

/// The window entry of `key_digest` in the head's lookup index: `None` when
/// the index holds none, or holds only a stale one (behind the cut).
pub(crate) fn window_entry(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    key_digest: &str,
) -> Result<Option<ResourceArchiveLookupEntryV1>, ResourceError> {
    window_entry_with(
        state,
        store,
        &crate::filter::StoreFilterPages(store),
        key_digest,
    )
}

/// [`window_entry`], reading the directory and the lookup index through
/// `pages` ([`FilterPages::window_lookup`]): through `store` on a host, through
/// the scope's held window objects in a boundary (G-142 Step 3).
pub(crate) fn window_entry_with(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    pages: &dyn FilterPages,
    key_digest: &str,
) -> Result<Option<ResourceArchiveLookupEntryV1>, ResourceError> {
    let Some(root) = &state.archive_head.directory_root else {
        return Ok(None);
    };
    let entry = pages.window_lookup(store, root, key_digest)?;
    Ok(entry.filter(|entry| {
        state
            .archive_horizon
            .as_ref()
            .is_none_or(|horizon| !horizon.is_stale(entry.r))
    }))
}

/// Reads the record a lookup entry names from its blob and checks it.
pub(crate) fn record_at(
    store: &dyn ResourceArchiveStore,
    entry: &ResourceArchiveLookupEntryV1,
    key: Option<&ResourceTerminalRecordKeyV1>,
) -> Result<ResourceTerminalArchiveRecordV1, ResourceError> {
    let blob = load_blob(store, &entry.blob_id)?;
    let record = blob
        .records
        .into_iter()
        .nth(usize::from(entry.ordinal))
        .ok_or_else(|| {
            ResourceError::InvalidDefinition(
                "resource archive lookup ordinal is outside its blob".to_owned(),
            )
        })?;
    check_record_at(&record, entry, key)?;
    Ok(record)
}

/// Checks the record at a lookup entry against the entry's key digest and,
/// when given, its typed key.
pub(crate) fn check_record_at(
    record: &ResourceTerminalArchiveRecordV1,
    entry: &ResourceArchiveLookupEntryV1,
    key: Option<&ResourceTerminalRecordKeyV1>,
) -> Result<(), ResourceError> {
    if key.is_some_and(|key| &record.key != key)
        || crate::resource_archive_lookup_key_digest(&record.key)? != entry.key_digest
    {
        return Err(ResourceError::InvalidDefinition(
            "resource archive lookup entry differs from its typed record".to_owned(),
        ));
    }
    crate::validate_resource_terminal_archive_record(record)
}

/// Loads one blob and authenticates its id.
pub(crate) fn load_blob(
    store: &dyn ResourceArchiveStore,
    blob_id: &str,
) -> Result<crate::ResourceArchiveBlobV1, ResourceError> {
    let bytes = store
        .load_resource_archive_object(crate::RESOURCE_ARCHIVE_BLOB_NAMESPACE, blob_id)?
        .ok_or_else(|| {
            ResourceError::NotFound("resource archive lookup blob is missing".to_owned())
        })?;
    decode_blob(blob_id, &bytes)
}

/// Decodes one blob's stored bytes and authenticates its id.
pub(crate) fn decode_blob(
    blob_id: &str,
    bytes: &[u8],
) -> Result<crate::ResourceArchiveBlobV1, ResourceError> {
    let blob: crate::ResourceArchiveBlobV1 = serde_json::from_slice(bytes).map_err(|error| {
        ResourceError::InvalidDefinition(format!(
            "resource archive object decoding failed: {error}"
        ))
    })?;
    let mut detached = blob.clone();
    detached.content_id.clear();
    if blob.content_id != blob_id
        || blob.content_id != crate::canonical_digest("canwu.resource.archive-blob.v1", &detached)?
        || blob.format_version != 1
        || blob.records.len() > crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES
    {
        return Err(ResourceError::InvalidDefinition(
            "resource archive lookup blob is forged or unbounded".to_owned(),
        ));
    }
    Ok(blob)
}

/// The lookup of one terminal record key through the window and, behind the
/// cut, the filter (§6): what every lookup answers, in a boundary through
/// the view's cache and scope slot, on a host through the store alone.
pub(crate) fn lookup_terminal_record(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    filter: &dyn FilterPages,
    key: &ResourceTerminalRecordKeyV1,
) -> Result<ResourceArchivedRecordV1<ResourceTerminalArchiveRecordV1>, ResourceError> {
    use canwu_api::ArchivedRecordV1 as Answer;
    if state.archive_head.directory_root.is_none() {
        return Ok(Answer::Absent);
    }
    let key_digest = crate::resource_archive_lookup_key_digest(key)?;
    if let Some(entry) = window_entry_with(state, store, filter, &key_digest)? {
        return Ok(Answer::Found(record_at(store, &entry, Some(key))?));
    }
    let Some(horizon) = state
        .archive_horizon
        .as_ref()
        .filter(|horizon| horizon.cut.is_some())
    else {
        return Ok(Answer::Absent);
    };
    match key {
        ResourceTerminalRecordKeyV1::Outcome(_) | ResourceTerminalRecordKeyV1::Loss(_) => {
            let Some(root) = &horizon.filter_root else {
                return Ok(Answer::Absent);
            };
            Ok(
                match crate::filter::find_filter_entry(filter, root, &key_digest)? {
                    Some(entry) => Answer::BehindHorizon(entry.behind()),
                    None => Answer::Absent,
                },
            )
        }
        _ => Ok(Answer::BehindHorizon(
            ResourceArchiveBehindHorizonV1::NotInWindow {
                cut_revision: horizon.cut_revision(),
            },
        )),
    }
}

/// Maps a missing chain object of a host read under the horizon limit to
/// [`ResourceError::ArchiveBehindHorizon`]: on a root that may have been
/// swept, it is not store damage to the host's knowledge.
pub(crate) fn host_missing_is_behind(state: &ResourceState, error: ResourceError) -> ResourceError {
    match error {
        ResourceError::NotFound(message) if state.limits.archive_horizon.is_some() => {
            ResourceError::ArchiveBehindHorizon(message)
        }
        error => error,
    }
}

/// Whether a holding of `key` may be written now (G-140, §4): the record is
/// hot (in the root or a hot terminal bucket), or archived with its
/// revision at or after the line. A holder that first holds an already
/// archived record calls this against the resource root at its own cut, in
/// the boundary system or command settlement that writes the holding; a
/// refusal is that operation's recorded refusal.
///
/// The caller declares the reads it makes: the live root (`canwu.resource`
/// `runtime`) and the hot terminal buckets
/// ([`crate::resource_hot_terminal_state_key`]).
pub fn resource_archive_pin_admissible_in_view(
    view: &canwu_api::SimulationView<'_>,
    key: &ResourceTerminalRecordKeyV1,
) -> Result<bool, CanwuError> {
    let Some((_, state)) = crate::resource_root_in_view(view, [key.clone()])? else {
        return Ok(false);
    };
    if crate::root::state_holds(&state, key) {
        return Ok(true);
    }
    admissible_archived(
        &state,
        &crate::plugin::ViewResourceArchiveProvider(view),
        key,
    )
    .map_err(|error| CanwuError::new(ErrorCode::InvalidArchive, error.to_string()))
}

/// The host-side form of [`resource_archive_pin_admissible_in_view`] on a
/// whole state. Advisory only: a host's check can be several commits stale.
pub fn resource_archive_pin_admissible(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    key: &ResourceTerminalRecordKeyV1,
) -> Result<bool, ResourceError> {
    if crate::root::state_holds(state, key) {
        return Ok(true);
    }
    admissible_archived(state, store, key)
}

fn admissible_archived(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    key: &ResourceTerminalRecordKeyV1,
) -> Result<bool, ResourceError> {
    let key_digest = crate::resource_archive_lookup_key_digest(key)?;
    let Some(entry) = window_entry(state, store, &key_digest)? else {
        return Ok(false);
    };
    Ok(match &state.archive_horizon {
        Some(horizon) => horizon.entry_revision(entry.r) >= horizon.line_revision(),
        None => true,
    })
}

/// The horizon state of a run's resource root (G-140), through a targeted
/// read of the live root only: the cut, the line, an open advance, an open
/// prune pass and the filter root. `None` without a resource root or before
/// the first commit under the limit. A host reads here whether another step
/// is due and whether the prune pass ended before a month-end save.
pub fn resource_archive_horizon<H: canwu_api::CanwuRun + ?Sized>(
    run: &H,
) -> Result<Option<ResourceArchiveHorizonStateV1>, CanwuError> {
    Ok(crate::query::live_root_read(run, |state| state.archive_horizon.clone())?.flatten())
}

/// The filter root in force of a run's resource archive, for
/// [`prefill_resource_archive_filter_cache`]; `None` while the filter is
/// empty.
pub fn resource_archive_filter_root<H: canwu_api::CanwuRun + ?Sized>(
    run: &H,
) -> Result<Option<String>, CanwuError> {
    Ok(resource_archive_horizon(run)?.and_then(|horizon| horizon.filter_root))
}

/// The resource archive's floor for a run (G-138 step A's rule): its cut
/// revision under [`RESOURCE_ARCHIVE_FLOOR_KEY`] when the run has a cut;
/// otherwise the floor names no resource base (base 1). Take it on the
/// durable save's run when the save is written, and on the live run at
/// sweep time; the sweep's floor is [`ArchiveSweepFloorV1::lowest`] of
/// the two.
pub fn resource_archive_sweep_floor<H: canwu_api::CanwuRun + ?Sized>(
    run: &H,
) -> Result<ArchiveSweepFloorV1, CanwuError> {
    let mut floor = ArchiveSweepFloorV1::default();
    if let Some(cut) = resource_archive_horizon(run)?.and_then(|horizon| horizon.cut) {
        floor.raise(RESOURCE_ARCHIVE_FLOOR_KEY, cut.revision);
    }
    Ok(floor)
}

impl From<&ResourceArchiveRetentionHandleV1> for ArchiveSweepHandle {
    fn from(handle: &ResourceArchiveRetentionHandleV1) -> Self {
        Self {
            phase: match handle.phase {
                ResourceArchiveRetentionPhaseV1::Prepared => ArchiveSweepHandlePhase::Prepared,
                ResourceArchiveRetentionPhaseV1::Verified => ArchiveSweepHandlePhase::Verified,
                ResourceArchiveRetentionPhaseV1::DurableIngress => {
                    ArchiveSweepHandlePhase::DurableIngress
                }
                ResourceArchiveRetentionPhaseV1::Committed
                | ResourceArchiveRetentionPhaseV1::RejectedStale
                | ResourceArchiveRetentionPhaseV1::Abandoned => ArchiveSweepHandlePhase::Settled,
            },
            objects: handle.object_ids.clone(),
        }
    }
}

/// Checks, before a run is restored from a save, that the store still holds
/// what the save needs (§7), and that an open advance's kept carry set
/// places its pins as the index does. O(1) without an open advance: at most
/// five objects.
///
/// The save's base is its cut revision, else 1. A `floor` (the host's store
/// floor) above that base fails with
/// [`ErrorCode::ArchiveBehindHorizon`], naming both: last month's save after
/// this month's sweep. Otherwise it loads the head directory, the cut
/// directory, the head's lookup root page (that page alone), the filter root
/// page and, while
/// an advance with a started build is open, its staged filter root. A
/// missing lookup or filter root while the floor is above 1 is
/// `ArchiveBehindHorizon` (an earlier save with the same cut whose index was
/// swept); any other missing or forged object is `InvalidArchive`.
///
/// While an advance is open it then recomputes the advance's kept carry set
/// once from every pin it holds (one index path per pin) and refuses a kept
/// set that differs with [`ErrorCode::InvalidDomainRecord`], its message
/// naming the resource archive horizon state and the first pin that differs
/// (CM Design's ruling on the carry set, (a)). It does not compare the
/// kept pins with the run's own: those can be a boundary ahead of the kept
/// set (see [`ResourceArchiveCarryV1`]), and the save is valid.
///
/// It does not find damage below the roots; the strict prefill
/// ([`prefill_resource_archive_filter_cache`]) does, up to the cache's cap,
/// and [`audit_resource_archive_horizon_filter`] beyond it.
pub fn check_resource_archive_restore<H: canwu_api::CanwuRun + ?Sized>(
    run: &H,
    store: &dyn ResourceArchiveStore,
    floor: &ArchiveSweepFloorV1,
) -> Result<(), CanwuError> {
    let Some((head, horizon)) = crate::query::live_root_read(run, |state| {
        (
            state.archive_head.directory_root.clone(),
            state.archive_horizon.clone(),
        )
    })?
    else {
        return Ok(());
    };
    let horizon = horizon.as_ref();
    let base = horizon
        .and_then(|horizon| horizon.cut.as_ref())
        .map_or(1, |cut| cut.revision);
    let floor_base = floor.base(RESOURCE_ARCHIVE_FLOOR_KEY);
    if floor_base > base {
        return Err(CanwuError::new(
            ErrorCode::ArchiveBehindHorizon,
            format!(
                "the save's resource archive base is revision {base}, behind the store floor {floor_base}"
            ),
        ));
    }
    let invalid =
        |error: ResourceError| CanwuError::new(ErrorCode::InvalidArchive, error.to_string());
    let Some(head) = &head else {
        return Ok(());
    };
    let directory = crate::load_resource_archive_directory(store, head).map_err(invalid)?;
    if let Some(cut) = horizon.and_then(|horizon| horizon.cut.as_ref()) {
        crate::load_resource_archive_directory(store, &cut.directory_root).map_err(invalid)?;
    }
    let swept_root = |what: &str| {
        CanwuError::new(
            ErrorCode::ArchiveBehindHorizon,
            format!("the save's resource archive {what} root is gone: its head {head} was swept"),
        )
    };
    let missing = |error: ResourceError, what: &str| match error {
        ResourceError::NotFound(_) if floor_base > 1 => swept_root(what),
        error => invalid(error),
    };
    crate::load_resource_archive_lookup_page(store, &directory.lookup_root, "")
        .map_err(|error| missing(error, "lookup"))?;
    let mut roots: Vec<&str> = Vec::new();
    if let Some(horizon) = horizon {
        if let Some(root) = &horizon.filter_root {
            roots.push(root);
        }
        if let Some(advance) = &horizon.advance
            && advance.build_cursor
                != ResourceArchiveSourcePositionV1::first_of(horizon.cut_revision())
            && let Some(root) = &advance.staged_filter_root
        {
            roots.push(root);
        }
    }
    for root in roots {
        crate::filter::load_filter_page(store, root, "")
            .map_err(|error| missing(error, "filter"))?;
    }
    // The kept carry set, recomputed once from every pin it holds (CM
    // Design's ruling on the carry set, (a)).
    if let Some(horizon) = horizon
        && let Some(advance) = &horizon.advance
    {
        let carry = &advance.carry;
        let reader = crate::horizon_step::StepReader::at_head(Some(head.clone()), store);
        let recomputed = crate::horizon_step::place_pins(
            horizon,
            &reader,
            advance.cut_revision(),
            carry
                .leaving
                .keys()
                .chain(&carry.staying)
                .chain(&carry.unresolved),
            None,
        )
        .map_err(|error| missing(error, "lookup"))?;
        if recomputed != advance.carry {
            return Err(CanwuError::new(
                ErrorCode::InvalidDomainRecord,
                format!(
                    "resource archive horizon state keeps a carry set that differs from the index: {}",
                    carry_difference(&advance.carry, &recomputed)
                ),
            ));
        }
    }
    Ok(())
}

/// The first difference between a kept carry set and the recomputed one,
/// for the load check's message.
fn carry_difference(kept: &ResourceArchiveCarryV1, recomputed: &ResourceArchiveCarryV1) -> String {
    let place = |carry: &ResourceArchiveCarryV1, key: &str| {
        if carry.leaving.contains_key(key) {
            "leaving"
        } else if carry.staying.contains(key) {
            "staying"
        } else if carry.unresolved.contains(key) {
            "unresolved"
        } else {
            "not placed"
        }
    };
    let keys = kept
        .leaving
        .keys()
        .chain(&kept.staying)
        .chain(&kept.unresolved)
        .chain(recomputed.leaving.keys())
        .chain(&recomputed.staying)
        .chain(&recomputed.unresolved)
        .collect::<BTreeSet<_>>();
    for key in keys {
        let (was, is) = (place(kept, key.as_str()), place(recomputed, key.as_str()));
        if was != is || kept.leaving.get(key) != recomputed.leaving.get(key) {
            return format!("pin {key} is kept {was} and recomputed {is}");
        }
    }
    "no key differs".to_owned()
}

/// The kept carry set of `state`'s open advance recomputed from `pins`
/// (CM Design's ruling on the carry set, (a)): every pinned key looked up
/// in the head's index and placed, as [`ResourceArchiveCarryV1`] describes.
/// `None` while no advance is open.
///
/// After every boundary in which the report phase reconciled the kept set
/// it equals the advance's kept [`ResourceArchiveAdvanceV1::carry`] for the
/// pins the run gives ([`canwu_api::Canwu::archive_pins`] of
/// [`RESOURCE_ARCHIVE_PIN_ARCHIVE`]); see [`ResourceArchiveCarryV1`]. It
/// reads one index path per pin: a check, never part of a step.
pub fn recompute_resource_archive_carry(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    pins: &canwu_api::ArchivePinSet,
) -> Result<Option<ResourceArchiveCarryV1>, ResourceError> {
    if pins.archive != RESOURCE_ARCHIVE_PIN_ARCHIVE {
        return Err(ResourceError::InvalidDefinition(
            "the pins are not the resource archive's".to_owned(),
        ));
    }
    let Some((horizon, advance)) = state
        .archive_horizon
        .as_ref()
        .and_then(|horizon| horizon.advance.as_ref().map(|advance| (horizon, advance)))
    else {
        return Ok(None);
    };
    let reader = crate::horizon_step::StepReader::new(state, store);
    crate::horizon_step::place_pins(
        horizon,
        &reader,
        advance.cut_revision(),
        pins.pins.keys(),
        None,
    )
    .map(Some)
}

/// Reconciles the open advance's kept carry set with `pins` (CM Design's
/// ruling on the carry set, (a)): a key no pin names any more leaves it,
/// and a key pinned since the last reconcile is looked up once and placed.
/// Returns whether the kept set changed; nothing to do without an open
/// advance.
pub(crate) fn reconcile_resource_archive_carry(
    state: &mut ResourceState,
    store: &dyn ResourceArchiveStore,
    pins: &canwu_api::ArchivePinSet,
) -> Result<bool, ResourceError> {
    let Some((horizon, advance)) = state
        .archive_horizon
        .as_ref()
        .and_then(|horizon| horizon.advance.as_ref().map(|advance| (horizon, advance)))
    else {
        return Ok(false);
    };
    let reader = crate::horizon_step::StepReader::new(state, store);
    let placed = crate::horizon_step::place_pins(
        horizon,
        &reader,
        advance.cut_revision(),
        pins.pins.keys(),
        Some(&advance.carry),
    )?;
    if placed == advance.carry {
        return Ok(false);
    }
    if let Some(advance) = state
        .archive_horizon
        .as_mut()
        .and_then(|horizon| horizon.advance.as_mut())
    {
        advance.carry = placed;
    }
    Ok(true)
}

/// Fills the run's filter page cache from `filter_root` (§6), reading each
/// page through the handle's own provider, breadth-first, until the decoded
/// pages reach the cache's cap.
///
/// It is **strict**: each page's id and prefix are checked, and a missing or
/// forged page fails with [`ErrorCode::InvalidArchive`] naming it; nothing
/// below a failed page is cached. A prefill that completes below the cap is
/// therefore an integrity check of the whole filter; above the cap it stops,
/// reports `complete: false`, and leaves the deeper pages unchecked, for
/// [`audit_resource_archive_horizon_filter`]. It changes no digest and
/// writes no state. Run it inside a fresh restore before keeping a save and
/// at load; after a monthly close the same call reads only the pages not yet
/// cached.
pub fn prefill_resource_archive_filter_cache(
    cache: &canwu_api::ArchiveObjectCacheHandle,
    filter_root: &str,
) -> Result<ResourceArchivePrefillReportV1, CanwuError> {
    let started = std::time::Instant::now();
    let store = HandleStore(cache);
    let cap = cache.cache().cap_bytes();
    let mut report = ResourceArchivePrefillReportV1 {
        pages_read: 0,
        bytes_cached: 0,
        complete: true,
        elapsed: std::time::Duration::ZERO,
    };
    let mut queue = VecDeque::from([(filter_root.to_owned(), String::new())]);
    while let Some((id, prefix)) = queue.pop_front() {
        let cached = cache
            .cache()
            .get(crate::RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, &id)
            .and_then(|value| value.downcast::<CachedFilterPage>().ok())
            .filter(|cached| cached.prefix == prefix);
        let page = if let Some(cached) = cached {
            cached.page.clone()
        } else {
            if report.bytes_cached >= cap || cache.cache().cached_bytes() >= cap {
                report.complete = false;
                break;
            }
            let (_, decoded, _) =
                crate::filter::load_filter_page(&store, &id, &prefix).map_err(|error| {
                    CanwuError::new(
                        ErrorCode::InvalidArchive,
                        format!("resource archive filter page {id}: {error}"),
                    )
                })?;
            report.pages_read += 1;
            let bytes = decoded.decoded_bytes();
            report.bytes_cached += bytes;
            let decoded = Arc::new(decoded);
            cache.cache().insert_in_tier(
                crate::RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
                &id,
                Arc::new(CachedFilterPage {
                    prefix: prefix.clone(),
                    page: decoded.clone(),
                }),
                bytes,
                filter_page_tier(&decoded),
            );
            decoded
        };
        if let crate::filter::DecodedFilterPage::Interior { zero, one } = page.as_ref() {
            for (child, bit) in [(zero, '0'), (one, '1')] {
                if let Some(child) = child {
                    queue.push_back((child.clone(), format!("{prefix}{bit}")));
                }
            }
        }
    }
    report.elapsed = started.elapsed();
    Ok(report)
}

/// The cache tier of a filter page (review r1a, R5): interior pages are
/// kept longer than leaves, since every walk below them reads them.
pub(crate) fn filter_page_tier(
    page: &crate::filter::DecodedFilterPage,
) -> canwu_api::ArchiveObjectTier {
    match page {
        crate::filter::DecodedFilterPage::Interior { .. } => canwu_api::ArchiveObjectTier::Interior,
        crate::filter::DecodedFilterPage::Leaf(_) => canwu_api::ArchiveObjectTier::Leaf,
    }
}
/// A filter page as the object cache holds it: decoded, with the prefix it
/// was checked at. (A scope holds its pages in a
/// [`crate::filter::ScopeFilterTree`] instead.)
#[derive(Debug)]
pub(crate) struct CachedFilterPage {
    pub(crate) prefix: String,
    pub(crate) page: Arc<crate::filter::DecodedFilterPage>,
}

/// The most lookup-index pages one [`ScopeWindow`] holds (G-142 Step 3),
/// **per head directory**: 8,192. The scope's total is bounded apart, by
/// [`crate::filter::MAX_SCOPE_HELD_BYTES`] across every tree and window it
/// holds. 2,048 fresh keys in an index of 10^6 records visit about 6,000
/// pages; in one of 10^4 records, about 1,500 (every page they reach).
pub(crate) const MAX_SCOPE_HELD_WINDOW_PAGES: usize = 8_192;

/// What a held head directory is charged against the scope's budget.
const HELD_DIRECTORY_BYTES: u64 = 512;

/// What a held lookup page is charged against the scope's budget: an
/// estimate of its decoded size and its place in the window's map.
fn held_lookup_page_bytes(
    id: &str,
    prefix: &str,
    page: &crate::ResourceArchiveLookupPageV1,
) -> u64 {
    // Map entry and `Arc`: 224 bytes and the id and prefix strings (twice
    // the prefix, the page's own and the held one). An entry is two 64-hex
    // strings and two numbers; a child is a nibble and a 64-hex id.
    224 + (id.len() + 2 * prefix.len()) as u64
        + 192 * page.entries.len() as u64
        + 130 * page.children.len() as u64
}

/// The window objects one scope (a boundary, a command admission, a
/// diagnostic scope) holds for one head directory (G-142 Step 3): the
/// directory's lookup root, read and authenticated once, and the lookup
/// pages its lookups read, each authenticated by its id and checked at the
/// prefix it was reached by, up to [`MAX_SCOPE_HELD_WINDOW_PAGES`] and the
/// scope's byte budget. All are content-addressed and immutable, so a held
/// object answers exactly as a reload would. Ordered by id; nothing in it
/// outlives the scope, and it never touches the run's object cache.
///
/// Like the object cache (S28), a held object answers for a store that
/// loses it during the scope: a sweep or a tampering in the middle of a
/// boundary, or of a host's long-lived detached view, fails only the next
/// scope's read, where 0.32.0 failed the scope's next lookup. A held
/// interior filter page goes further ([`crate::filter::FilterPages::touch`]):
/// if the cache also evicted it, the held visit re-inserts it, so later
/// scopes answer it from the cache until it is evicted again (S28).
pub(crate) struct ScopeWindow {
    lookup_root: String,
    pages: std::sync::Mutex<BTreeMap<String, (String, Arc<crate::ResourceArchiveLookupPageV1>)>>,
    cap: usize,
    budget: Arc<crate::filter::ScopeHeldBudget>,
}

/// What a lookup through a [`ScopeWindow`] used.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScopeWindowCounts {
    /// Lookup pages taken from the scope.
    pub(crate) held: u64,
    /// Lookup pages read through the store.
    pub(crate) loaded: u64,
}

impl ScopeWindow {
    /// The window of the directory `root`, read and authenticated through
    /// `store`, holding at most `cap` lookup pages charged to `budget`. If
    /// `cap` is 0 or the budget has no room for the directory, the window
    /// charges and holds nothing ([`Self::holds`] is false) and serves one
    /// lookup only.
    pub(crate) fn load(
        store: &dyn ResourceArchiveStore,
        root: &str,
        cap: usize,
        budget: Arc<crate::filter::ScopeHeldBudget>,
    ) -> Result<Self, ResourceError> {
        let directory = crate::load_resource_archive_directory(store, root)?;
        let holds = cap > 0 && budget.reserve(HELD_DIRECTORY_BYTES);
        Ok(Self {
            lookup_root: directory.lookup_root,
            pages: std::sync::Mutex::default(),
            cap: if holds { cap } else { 0 },
            budget,
        })
    }

    /// Whether the scope may keep it: its directory is charged.
    pub(crate) const fn holds(&self) -> bool {
        self.cap > 0
    }

    /// The bytes its directory and lookup pages account for, recounted from
    /// what it holds rather than from the budget (for the diagnostics).
    pub(crate) fn recounted_bytes(&self) -> u64 {
        if !self.holds() {
            return 0;
        }
        HELD_DIRECTORY_BYTES
            + self
                .pages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .map(|(id, (prefix, page))| held_lookup_page_bytes(id, prefix, page))
                .sum::<u64>()
    }

    /// How many lookup pages it holds.
    pub(crate) fn held_pages(&self) -> usize {
        self.pages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// The lookup-index entry of `key_digest`: each page from the scope
    /// when held at the same prefix, otherwise read and authenticated
    /// through `store` and, while under the cap and the budget, held.
    /// Answers as [`crate::find_resource_archive_lookup_entry`] does.
    pub(crate) fn lookup(
        &self,
        store: &dyn ResourceArchiveStore,
        key_digest: &str,
        counts: &mut ScopeWindowCounts,
    ) -> Result<Option<ResourceArchiveLookupEntryV1>, ResourceError> {
        crate::archive::find_lookup_entry_through(&self.lookup_root, key_digest, |id, prefix| {
            if let Some(page) = self
                .pages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(id)
                .filter(|(held_at, _)| held_at == prefix)
                .map(|(_, page)| page.clone())
            {
                counts.held += 1;
                return Ok(page);
            }
            let page = Arc::new(crate::archive::load_resource_archive_lookup_page(
                store, id, prefix,
            )?);
            counts.loaded += 1;
            let mut pages = self
                .pages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if pages.len() < self.cap
                && !pages.contains_key(id)
                && self
                    .budget
                    .reserve(held_lookup_page_bytes(id, prefix, &page))
            {
                pages.insert(id.to_owned(), (prefix.to_owned(), page.clone()));
            }
            Ok(page)
        })
    }
}

/// The store a cache handle's provider serves, read-only.
struct HandleStore<'a>(&'a canwu_api::ArchiveObjectCacheHandle);

impl ResourceArchiveStore for HandleStore<'_> {
    fn store_resource_archive_object(
        &self,
        _namespace: &str,
        _object_id: &str,
        _bytes: &[u8],
    ) -> Result<(), ResourceError> {
        Err(ResourceError::InvalidLifecycle(
            "a filter prefill is read-only".to_owned(),
        ))
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        self.0
            .load_object(namespace, object_id)
            .map_err(|error| ResourceError::InvalidDefinition(error.to_string()))
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        Err(ResourceError::InvalidLifecycle(
            "a filter prefill is read-only".to_owned(),
        ))
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        Err(ResourceError::InvalidLifecycle(
            "a filter prefill is read-only".to_owned(),
        ))
    }
}

/// The offline audit of the filter in force (§7): every page read and
/// checked (id, prefix, shape, interior pages over more than 64 keys), and
/// the key count against the root's. Not part of a restore: it reads the
/// whole filter.
pub fn audit_resource_archive_horizon_filter(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
) -> Result<(), ResourceError> {
    let Some(horizon) = &state.archive_horizon else {
        return Ok(());
    };
    let mut roots = vec![(horizon.filter_root.as_ref(), horizon.filter_count)];
    if let Some(advance) = &horizon.advance {
        roots.push((
            advance.staged_filter_root.as_ref(),
            advance.staged_filter_count,
        ));
    }
    for (root, expected) in roots {
        let count = match root {
            Some(root) => crate::filter::audit_filter(store, root, &mut String::new())?,
            None => 0,
        };
        if count != expected {
            return Err(ResourceError::InvalidDefinition(
                "resource archive filter holds another number of keys than its root counts"
                    .to_owned(),
            ));
        }
    }
    Ok(())
}

/// The id of every filter page a live run reads or may read (§7, F372): the
/// filter in force and an open advance's staged filter, for the head state
/// and for each queued commit (by its directory root, as
/// [`crate::live_resource_archive_lookup_pages`] takes them). Every page of
/// a named tree must be present.
pub fn live_resource_archive_filter_pages<'a>(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    queued_directory_roots: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeSet<String>, ResourceError> {
    let mut pages = BTreeSet::new();
    if let Some(horizon) = &state.archive_horizon {
        for root in [
            horizon.filter_root.as_ref(),
            horizon
                .advance
                .as_ref()
                .and_then(|advance| advance.staged_filter_root.as_ref()),
        ]
        .into_iter()
        .flatten()
        {
            crate::filter::collect_filter_pages(store, root, &mut pages)?;
        }
    }
    for root in queued_directory_roots {
        let directory = crate::load_resource_archive_directory(store, root)?;
        if let Some(horizon) = &directory.horizon {
            for root in [
                horizon.filter_root.as_ref(),
                horizon.staged_filter_root.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                crate::filter::collect_filter_pages(store, root, &mut pages)?;
            }
        }
    }
    Ok(pages)
}

/// Finds an archive maintenance receipt by its sequence: hot in the root, or
/// archived and in the window.
pub(crate) fn receipt_by_sequence(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    sequence: u64,
) -> Result<Option<ResourceArchiveMaintenanceReceiptV1>, ResourceError> {
    if let Some(receipt) = state.archive_maintenance_receipts.get(&sequence) {
        return Ok(Some(receipt.clone()));
    }
    let key = ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(sequence);
    let digest = crate::resource_archive_lookup_key_digest(&key)?;
    let Some(entry) = window_entry(state, store, &digest)? else {
        return Ok(None);
    };
    match record_at(store, &entry, Some(&key))?.payload {
        ResourceTerminalArchivePayloadV1::ArchiveMaintenanceReceipt(receipt) => Ok(Some(receipt)),
        _ => Err(ResourceError::InvalidDefinition(
            "resource archived receipt has the wrong typed payload".to_owned(),
        )),
    }
}

/// The commit point a committed receipt dated under the limit stands for, or
/// `None` when it is not an applied receipt of `revision` with its dating.
pub(crate) fn commit_point(
    receipt: &ResourceArchiveMaintenanceReceiptV1,
    revision: u64,
) -> Option<ResourceArchiveCommitPointV1> {
    if receipt.disposition != ResourceArchiveMaintenanceDispositionV1::Applied
        || receipt.revision != Some(revision)
    {
        return None;
    }
    let head = receipt.head_record_count?;
    Some(ResourceArchiveCommitPointV1 {
        revision,
        receipt_sequence: receipt.sequence,
        directory_root: receipt.directory_root.clone(),
        behind_record_count: head.checked_sub(u64::from(receipt.archived_records))?,
    })
}

/// A receipt's date: its `applied_at`, or `dated_from` for one applied
/// before the limit.
pub(crate) fn receipt_date(
    horizon: &ResourceArchiveHorizonStateV1,
    receipt: &ResourceArchiveMaintenanceReceiptV1,
) -> SimTime {
    receipt.applied_at.unwrap_or(horizon.dated_from)
}

/// The host-side reason a horizon step cannot be prepared as asked.
pub(crate) fn invalid_input(message: impl Into<String>) -> ResourceError {
    ResourceError::InvalidDefinition(message.into())
}

/// Every key the filter would enter for a leaving record.
pub(crate) fn leaving_entry(
    record: &ResourceTerminalArchiveRecordV1,
) -> Result<Option<FilterEntry>, ResourceError> {
    crate::filter::filter_entry_of(record)
}

/// The pin holders of an [`canwu_api::ArchivePinSet`] by key, first holder
/// first.
pub(crate) fn first_holder(holders: &BTreeSet<ArchivePinHolder>) -> ArchivePinHolder {
    holders.iter().next().cloned().unwrap_or(ArchivePinHolder {
        plugin: String::new(),
        holder: String::new(),
    })
}

/// [`LOOKUP_PATH_BYTES_PER_LEAF`] for the step planner.
pub(crate) const fn lookup_bytes_per_leaf() -> u64 {
    LOOKUP_PATH_BYTES_PER_LEAF
}
