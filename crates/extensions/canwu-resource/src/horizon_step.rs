//! One horizon step of the resource archive (G-140, §5): the host-side
//! prepare, the canonical assembly the enqueue repeats, and the checks a
//! boundary makes in state before it applies the step.

use crate::filter::{FilterEntry, FilterExtension};
use crate::horizon::*;
use crate::{
    BatchExtras, PreparedResourceArchiveBatchV1, ResourceArchiveLookupEntryV1,
    ResourceArchiveMaintenanceDispositionV1, ResourceArchiveStore, ResourceError, ResourceState,
    ResourceTerminalArchiveRecordV1, ResourceTerminalRecordKeyV1, VerifiedResourceArchiveCommitV1,
};
use canwu_api::{ArchivePinSet, CanwuError, SimTime};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// A store that remembers what it loaded: the per-apply page memo of a
/// boundary (§5), and a prepare's reads.
pub(crate) struct MemoStore<'a> {
    inner: &'a dyn ResourceArchiveStore,
    loaded: RefCell<LoadedObjects>,
    /// Bytes loaded from `inner`, each object once.
    loaded_bytes: Cell<u64>,
}

/// What a [`MemoStore`] loaded, by namespace and id.
type LoadedObjects = BTreeMap<(String, String), Option<Vec<u8>>>;

impl<'a> MemoStore<'a> {
    pub(crate) fn new(inner: &'a dyn ResourceArchiveStore) -> Self {
        Self {
            inner,
            loaded: RefCell::new(BTreeMap::new()),
            loaded_bytes: Cell::new(0),
        }
    }
}

impl ResourceArchiveStore for MemoStore<'_> {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), ResourceError> {
        self.inner
            .store_resource_archive_object(namespace, object_id, bytes)
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        let key = (namespace.to_owned(), object_id.to_owned());
        if let Some(bytes) = self.loaded.borrow().get(&key) {
            return Ok(bytes.clone());
        }
        let bytes = self
            .inner
            .load_resource_archive_object(namespace, object_id)?;
        if let Some(bytes) = &bytes {
            self.loaded_bytes
                .set(self.loaded_bytes.get() + bytes.len() as u64);
        }
        self.loaded.borrow_mut().insert(key, bytes.clone());
        Ok(bytes)
    }

    fn persist_resource_archive_retention(
        &self,
        handle: &crate::ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        self.inner.persist_resource_archive_retention(handle)
    }

    fn finalize_resource_archive_retention(
        &self,
        handle_id: &str,
        phase: crate::ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        self.inner
            .finalize_resource_archive_retention(handle_id, phase)
    }
}

/// What one step's prepare, enqueue check or apply check reads (review
/// r1a, R1 and R4): every object through one [`MemoStore`], so each object
/// is loaded from the host's store at most once a step whatever path reads
/// it (carry, build walk, line search, receipt lookups), and the
/// directories, lookup pages and source blobs decoded and authenticated
/// once a step, however many keys read them. Only a memo: every answer is
/// the one a fresh read gives.
pub(crate) struct StepReader<'a> {
    memo: MemoStore<'a>,
    /// The head directory the step's index lookups start from.
    head: Option<String>,
    directories: RefCell<BTreeMap<String, Rc<crate::ResourceArchiveIndexDirectoryV1>>>,
    pages: RefCell<BTreeMap<(String, String), Rc<crate::ResourceArchiveLookupPageV1>>>,
    blobs: RefCell<BTreeMap<String, (Rc<crate::ResourceArchiveBlobV1>, u64)>>,
}

impl<'a> StepReader<'a> {
    pub(crate) fn new(state: &ResourceState, store: &'a dyn ResourceArchiveStore) -> Self {
        Self::at_head(state.archive_head.directory_root.clone(), store)
    }

    /// A reader whose index lookups start from the directory `head`.
    pub(crate) fn at_head(head: Option<String>, store: &'a dyn ResourceArchiveStore) -> Self {
        Self {
            memo: MemoStore::new(store),
            head,
            directories: RefCell::new(BTreeMap::new()),
            pages: RefCell::new(BTreeMap::new()),
            blobs: RefCell::new(BTreeMap::new()),
        }
    }

    /// Bytes this reader loaded from the host's store so far, each object
    /// once.
    pub(crate) fn loaded_bytes(&self) -> u64 {
        self.memo.loaded_bytes.get()
    }

    /// One directory, authenticated once a step.
    pub(crate) fn directory(
        &self,
        root: &str,
    ) -> Result<Rc<crate::ResourceArchiveIndexDirectoryV1>, ResourceError> {
        if let Some(directory) = self.directories.borrow().get(root) {
            return Ok(directory.clone());
        }
        let directory = Rc::new(crate::load_resource_archive_directory(&self.memo, root)?);
        self.directories
            .borrow_mut()
            .insert(root.to_owned(), directory.clone());
        Ok(directory)
    }

    /// One lookup page at `prefix`, authenticated once a step.
    fn page(
        &self,
        id: &str,
        prefix: &str,
    ) -> Result<Rc<crate::ResourceArchiveLookupPageV1>, ResourceError> {
        let key = (id.to_owned(), prefix.to_owned());
        if let Some(page) = self.pages.borrow().get(&key) {
            return Ok(page.clone());
        }
        let page = Rc::new(crate::load_resource_archive_lookup_page(
            &self.memo, id, prefix,
        )?);
        self.pages.borrow_mut().insert(key, page.clone());
        Ok(page)
    }

    /// The pre-commit index entry of `key_digest`, stale ones included:
    /// [`crate::find_resource_archive_lookup_entry`] from the head
    /// directory, with the directory and each page decoded once a step.
    pub(crate) fn entry(
        &self,
        key_digest: &str,
    ) -> Result<Option<ResourceArchiveLookupEntryV1>, ResourceError> {
        let Some(head) = &self.head else {
            return Ok(None);
        };
        if !crate::is_lookup_digest(key_digest) {
            return Err(ResourceError::InvalidDefinition(
                "resource archive lookup key digest is malformed".to_owned(),
            ));
        }
        let mut page_id = self.directory(head)?.lookup_root.clone();
        for depth in 0..=crate::MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH {
            let page = self.page(&page_id, &key_digest[..depth])?;
            if page.children.is_empty() {
                return Ok(page
                    .entries
                    .iter()
                    .find(|entry| entry.key_digest == key_digest)
                    .cloned());
            }
            let Some(child) = page.children.get(&key_digest[depth..=depth]) else {
                return Ok(None);
            };
            page_id.clone_from(child);
        }
        Err(ResourceError::InvalidDefinition(
            "resource cold membership lookup exceeded its page-read bound".to_owned(),
        ))
    }

    /// One source blob with its stored size, decoded and authenticated
    /// once a step.
    pub(crate) fn blob(
        &self,
        blob_id: &str,
    ) -> Result<(Rc<crate::ResourceArchiveBlobV1>, u64), ResourceError> {
        if let Some((blob, bytes)) = self.blobs.borrow().get(blob_id) {
            return Ok((blob.clone(), *bytes));
        }
        let bytes = self
            .memo
            .load_resource_archive_object(crate::RESOURCE_ARCHIVE_BLOB_NAMESPACE, blob_id)?
            .ok_or_else(|| {
                ResourceError::NotFound("resource archive lookup blob is missing".to_owned())
            })?;
        let blob = Rc::new(decode_blob(blob_id, &bytes)?);
        let size = bytes.len() as u64;
        self.blobs
            .borrow_mut()
            .insert(blob_id.to_owned(), (blob.clone(), size));
        Ok((blob, size))
    }

    /// The record `entry` names, checked against its key and digest as
    /// [`record_at`] checks it, from the blob decoded once a step.
    pub(crate) fn record(
        &self,
        entry: &ResourceArchiveLookupEntryV1,
        key: Option<&ResourceTerminalRecordKeyV1>,
    ) -> Result<ResourceTerminalArchiveRecordV1, ResourceError> {
        let (blob, _) = self.blob(&entry.blob_id)?;
        let record = blob
            .records
            .get(usize::from(entry.ordinal))
            .cloned()
            .ok_or_else(|| {
                ResourceError::InvalidDefinition(
                    "resource archive lookup ordinal is outside its blob".to_owned(),
                )
            })?;
        check_record_at(&record, entry, key)?;
        Ok(record)
    }
}

impl ResourceArchiveStore for StepReader<'_> {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), ResourceError> {
        self.memo
            .store_resource_archive_object(namespace, object_id, bytes)
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        self.memo.load_resource_archive_object(namespace, object_id)
    }

    fn persist_resource_archive_retention(
        &self,
        handle: &crate::ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        self.memo.persist_resource_archive_retention(handle)
    }

    fn finalize_resource_archive_retention(
        &self,
        handle_id: &str,
        phase: crate::ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        self.memo
            .finalize_resource_archive_retention(handle_id, phase)
    }
}

/// The horizon values a directory records, from a state.
pub(crate) fn directory_horizon_of(
    horizon: &ResourceArchiveHorizonStateV1,
) -> ResourceArchiveDirectoryHorizonV1 {
    ResourceArchiveDirectoryHorizonV1 {
        line: horizon.line.clone(),
        cut: horizon.cut.clone(),
        filter_root: horizon.filter_root.clone(),
        filter_count: horizon.filter_count,
        staged_filter_root: horizon
            .advance
            .as_ref()
            .and_then(|advance| advance.staged_filter_root.clone()),
    }
}

/// The choices that fix a horizon step: everything else is derived from the
/// state and the store ([`assemble`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StepPlan {
    /// The selected candidates, by terminal sequence.
    pub(crate) selected: Vec<(u64, ResourceTerminalRecordKeyV1)>,
    /// The carried keys, in source order.
    pub(crate) carried: Vec<ResourceTerminalRecordKeyV1>,
    pub(crate) open: Option<ResourceArchiveHorizonOpenV1>,
    /// The build's new cursor, when the step builds.
    pub(crate) build_to: Option<ResourceArchiveSourcePositionV1>,
    /// The prune walk's end (`Some(None)` reaches the end of the key space),
    /// when the step prunes: the walk's own `to`, which is optional.
    #[allow(clippy::option_option)]
    pub(crate) prune_to: Option<Option<String>>,
    pub(crate) closes: bool,
}

impl StepPlan {
    /// The plan a prepared step was assembled from.
    pub(crate) fn of(
        state: &ResourceState,
        prepared: &PreparedResourceArchiveBatchV1,
    ) -> Result<Self, ResourceError> {
        let horizon = prepared
            .horizon
            .as_ref()
            .ok_or_else(|| invalid_input("an archive batch without a horizon is not a step"))?;
        let sequences: BTreeMap<&ResourceTerminalRecordKeyV1, u64> = state
            .terminal_archive_candidates
            .iter()
            .map(|(sequence, key)| (key, *sequence))
            .collect();
        let selected = prepared
            .selected
            .iter()
            .map(|key| {
                sequences
                    .get(key)
                    .map(|sequence| (*sequence, key.clone()))
                    .ok_or_else(|| {
                        invalid_input("a horizon step selects a record that is not a candidate")
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            selected,
            carried: prepared.carried.clone(),
            open: horizon.open.clone(),
            build_to: horizon.build.as_ref().map(|build| build.to.clone()),
            prune_to: horizon.prune_walk.as_ref().map(|walk| walk.to.clone()),
            closes: horizon.closes,
        })
    }
}

/// The advance a step works on: the one open, or the one it opens.
#[derive(Clone, Debug)]
struct StepAdvance {
    cut_in_force: u64,
    target: Option<ResourceArchiveCommitPointV1>,
    cursor: ResourceArchiveSourcePositionV1,
    staged_root: Option<String>,
    staged_count: u64,
}

impl StepAdvance {
    fn target_revision(&self) -> u64 {
        self.target.as_ref().map_or(1, |point| point.revision)
    }

    fn build_done(&self, cursor: &ResourceArchiveSourcePositionV1) -> bool {
        *cursor >= ResourceArchiveSourcePositionV1::first_of(self.target_revision())
    }
}

/// The commits of the window as an opening step's line search reads them
/// (review r1a, R2): the directory chain from the head down, walked as far
/// as the search asks, and the receipt of a revision only when the search
/// needs its date. A receipt is found among the hot receipts, else in the
/// membership pages of the commits after it, nearest first.
struct LineSearch<'s, 'r, 'a> {
    state: &'s ResourceState,
    horizon: &'s ResourceArchiveHorizonStateV1,
    reader: &'r StepReader<'a>,
    /// Directories by revision, from the head down to the lowest walked.
    chain: BTreeMap<u64, Rc<crate::ResourceArchiveIndexDirectoryV1>>,
    /// The next directory down the chain, with its revision.
    next: Option<(u64, String)>,
    /// Applied receipts by the directory root they name.
    receipts: BTreeMap<String, crate::ResourceArchiveMaintenanceReceiptV1>,
    /// Revisions whose membership pages were read for receipts.
    scanned: BTreeSet<u64>,
}

impl<'s, 'r, 'a> LineSearch<'s, 'r, 'a> {
    fn new(
        state: &'s ResourceState,
        horizon: &'s ResourceArchiveHorizonStateV1,
        reader: &'r StepReader<'a>,
    ) -> Self {
        Self {
            state,
            horizon,
            reader,
            chain: BTreeMap::new(),
            next: state
                .archive_head
                .directory_root
                .clone()
                .map(|root| (state.archive_head.revision, root)),
            receipts: state
                .archive_maintenance_receipts
                .values()
                .filter(|receipt| {
                    receipt.disposition == ResourceArchiveMaintenanceDispositionV1::Applied
                })
                .map(|receipt| (receipt.directory_root.clone(), receipt.clone()))
                .collect(),
            scanned: BTreeSet::new(),
        }
    }

    /// The directory of `revision`, walking the chain down to it.
    fn directory_at(
        &mut self,
        revision: u64,
    ) -> Result<Option<Rc<crate::ResourceArchiveIndexDirectoryV1>>, ResourceError> {
        while self
            .chain
            .first_key_value()
            .is_none_or(|(lowest, _)| *lowest > revision)
        {
            let Some((at, root)) = self.next.take() else {
                break;
            };
            let directory = self.reader.directory(&root)?;
            self.next = directory
                .previous_root
                .clone()
                .filter(|_| at > 1)
                .map(|previous| (at - 1, previous));
            self.chain.insert(at, directory);
        }
        Ok(self.chain.get(&revision).cloned())
    }

    /// Reads the receipts the commit of `revision` archived.
    fn scan(&mut self, revision: u64) -> Result<(), ResourceError> {
        if !self.scanned.insert(revision) {
            return Ok(());
        }
        let Some(directory) = self.directory_at(revision)? else {
            return Ok(());
        };
        for page_id in &directory.membership_pages {
            let page: crate::ResourceArchiveMembershipPageV1 = crate::load_encoded(
                self.reader,
                crate::RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
                page_id,
            )?
            .ok_or_else(|| {
                ResourceError::NotFound("resource archive membership page is missing".to_owned())
            })?;
            let mut detached = page.clone();
            detached.id.clear();
            detached.semantic_digest.clear();
            let digest =
                crate::canonical_digest("canwu.resource.archive-membership-page.v1", &detached)?;
            if page.id != *page_id || page.semantic_digest != digest || page.id != digest {
                return Err(ResourceError::InvalidDefinition(
                    "resource archive membership page is forged".to_owned(),
                ));
            }
            for membership in &page.memberships {
                if !matches!(
                    membership.key,
                    ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(_)
                ) {
                    continue;
                }
                let (blob, _) = self.reader.blob(&membership.blob_id)?;
                let record = blob
                    .records
                    .get(usize::from(membership.ordinal))
                    .ok_or_else(|| {
                        ResourceError::InvalidDefinition(
                            "resource archive membership ordinal is outside its blob".to_owned(),
                        )
                    })?;
                if let crate::ResourceTerminalArchivePayloadV1::ArchiveMaintenanceReceipt(receipt) =
                    &record.payload
                    && receipt.disposition == ResourceArchiveMaintenanceDispositionV1::Applied
                {
                    self.receipts
                        .entry(receipt.directory_root.clone())
                        .or_insert_with(|| receipt.clone());
                }
            }
        }
        Ok(())
    }

    /// The applied receipt of the commit of `revision`, if the window holds
    /// it. A commit's receipt is archived only by a later commit.
    fn receipt_at(
        &mut self,
        revision: u64,
    ) -> Result<Option<crate::ResourceArchiveMaintenanceReceiptV1>, ResourceError> {
        let Some(directory) = self.directory_at(revision)? else {
            return Ok(None);
        };
        let head = self.state.archive_head.revision;
        let mut later = revision;
        loop {
            if let Some(receipt) = self.receipts.get(&directory.id) {
                return Ok(Some(receipt.clone()));
            }
            if later >= head {
                return Ok(None);
            }
            later += 1;
            self.scan(later)?;
        }
    }

    /// The date of the commit of `revision`: `dated_from` before the first
    /// limited commit, else its receipt's.
    fn date(&mut self, revision: u64) -> Result<Option<SimTime>, ResourceError> {
        if revision < self.horizon.first_limited_revision {
            return Ok(Some(self.horizon.dated_from));
        }
        let horizon = self.horizon;
        Ok(self
            .receipt_at(revision)?
            .map(|receipt| receipt_date(horizon, &receipt)))
    }

    fn point(
        &mut self,
        revision: u64,
    ) -> Result<Option<ResourceArchiveCommitPointV1>, ResourceError> {
        Ok(self
            .receipt_at(revision)?
            .and_then(|receipt| commit_point(&receipt, revision)))
    }
}

/// The line the opening step of an advance draws at `before`, with the
/// receipt sequence of the commit before it; `None` when no forward line
/// can be drawn (N31, S39).
///
/// The line is the first commit after the line in force dated at or after
/// `before`, else the head. Commit dates never fall as revisions rise, so a
/// binary search finds it with O(log window) receipt reads; the commit
/// before it must be dated before `before`.
fn draw_line(
    search: &mut LineSearch<'_, '_, '_>,
    before: SimTime,
) -> Result<Option<(ResourceArchiveLineV1, Option<u64>)>, ResourceError> {
    let head = search.state.archive_head.revision;
    let first = search.horizon.line_revision().saturating_add(1).max(1);
    if first > head {
        return Ok(None);
    }
    let (mut low, mut high) = (first, head);
    while low < high {
        let middle = low + (high - low) / 2;
        let Some(date) = search.date(middle)? else {
            return Ok(None);
        };
        if date >= before {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    let line = low;
    if line == 1 && search.horizon.first_limited_revision > 1 {
        return Ok(None);
    }
    let Some(point) = search.point(line)? else {
        return Ok(None);
    };
    let previous = if line > 1 {
        let Some(previous) = search.point(line - 1)? else {
            return Ok(None);
        };
        if search.date(line - 1)?.is_none_or(|date| date >= before) {
            return Ok(None);
        }
        Some(previous.receipt_sequence)
    } else {
        None
    };
    Ok(Some((ResourceArchiveLineV1 { point, before }, previous)))
}

/// The checks an opening step's line and cut must pass, against the
/// receipts they name (§5 step 2): the apply's check, and the enqueue's,
/// which reads no window (review r1a, R2). Commit dates never fall as
/// revisions rise, so a line that passes is the one [`draw_line`] draws at
/// its `before`. Returns the line and the target cut.
#[allow(clippy::type_complexity)]
fn check_opening(
    state: &ResourceState,
    horizon: &ResourceArchiveHorizonStateV1,
    store: &dyn ResourceArchiveStore,
    open: &ResourceArchiveHorizonOpenV1,
) -> Result<
    Result<
        (ResourceArchiveLineV1, Option<ResourceArchiveCommitPointV1>),
        ResourceArchiveHorizonRefusalV1,
    >,
    ResourceError,
> {
    use ResourceArchiveHorizonRefusalV1 as Refusal;
    let head = state.archive_head.revision;
    if open.line_revision <= horizon.line_revision() || open.line_revision > head {
        return Ok(Err(Refusal::LineNotForward));
    }
    let line_receipt = receipt_by_sequence(state, store, open.line_receipt_sequence)?;
    let Some(point) = line_receipt
        .as_ref()
        .and_then(|receipt| commit_point(receipt, open.line_revision))
        .filter(|_| {
            line_receipt.as_ref().is_some_and(|receipt| {
                receipt_date(horizon, receipt) >= open.before || open.line_revision == head
            })
        })
    else {
        return Ok(Err(Refusal::LineMisplaced));
    };
    match (open.line_revision > 1, open.line_previous_receipt_sequence) {
        (true, Some(sequence)) => {
            let previous = receipt_by_sequence(state, store, sequence)?;
            if !previous.as_ref().is_some_and(|receipt| {
                commit_point(receipt, open.line_revision - 1).is_some()
                    && receipt_date(horizon, receipt) < open.before
            }) {
                return Ok(Err(Refusal::LineMisplaced));
            }
        }
        (false, None) => {}
        _ => return Ok(Err(Refusal::LineMisplaced)),
    }
    let line = ResourceArchiveLineV1 {
        point,
        before: open.before,
    };
    // The cut.
    let target = if open.cut_revision == horizon.cut_revision() {
        if open.cut_receipt_sequence != horizon.cut.as_ref().map(|cut| cut.receipt_sequence) {
            return Ok(Err(Refusal::CutMisplaced));
        }
        horizon.cut.clone()
    } else {
        if !cut_is_legal(horizon, open.cut_revision) {
            return Ok(Err(Refusal::CutMisplaced));
        }
        let Some(sequence) = open.cut_receipt_sequence else {
            return Ok(Err(Refusal::CutMisplaced));
        };
        let receipt = receipt_by_sequence(state, store, sequence)?;
        let Some(point) = receipt
            .as_ref()
            .and_then(|receipt| commit_point(receipt, open.cut_revision))
        else {
            return Ok(Err(Refusal::CutMisplaced));
        };
        Some(point)
    };
    Ok(Ok((line, target)))
}

/// Whether `cut` is a legal target for the advance opening now.
fn cut_is_legal(horizon: &ResourceArchiveHorizonStateV1, cut: u64) -> bool {
    cut == horizon.cut_revision()
        || (cut > horizon.cut_revision()
            && cut <= horizon.line_revision()
            && (horizon.first_limited_revision == 1 || cut >= horizon.first_limited_revision))
}

/// One leaving record, with its position.
struct Leaving<'b> {
    position: ResourceArchiveSourcePositionV1,
    record: &'b ResourceTerminalArchiveRecordV1,
}

/// The leaving records of `[cut_in_force, target)` at or after `from`, in
/// source order, revision by revision, until `visit` returns `false`. Each
/// directory and blob is read through `reader`, so once a step.
fn walk_leaving(
    reader: &StepReader<'_>,
    advance: &StepAdvance,
    from: &ResourceArchiveSourcePositionV1,
    visit: &mut dyn FnMut(Leaving<'_>) -> Result<bool, ResourceError>,
) -> Result<(), ResourceError> {
    let Some(target) = &advance.target else {
        return Ok(());
    };
    // Directories from the target cut down to the first revision to build.
    let mut directories = Vec::new();
    let mut revision = target.revision;
    let mut next = Some(target.directory_root.clone());
    while let Some(root) = next {
        if revision < from.revision.max(advance.cut_in_force) {
            break;
        }
        let directory = reader.directory(&root)?;
        next = directory.previous_root.clone();
        if revision < target.revision {
            directories.push((revision, directory));
        }
        if revision == 0 {
            break;
        }
        revision -= 1;
    }
    directories.reverse();
    for (revision, directory) in directories {
        let mut blobs: Vec<&String> = directory
            .blob_ids
            .iter()
            .chain(directory.carried.iter().flat_map(|carried| &carried.blobs))
            .collect();
        blobs.sort();
        for blob_id in blobs {
            let start = ResourceArchiveSourcePositionV1 {
                revision,
                blob_id: blob_id.clone(),
                ordinal: u32::MAX,
            };
            if start < *from {
                continue;
            }
            let (blob, _) = reader.blob(blob_id)?;
            for (ordinal, record) in blob.records.iter().enumerate() {
                let position = ResourceArchiveSourcePositionV1 {
                    revision,
                    blob_id: blob_id.clone(),
                    ordinal: u32::try_from(ordinal).map_err(|_| ResourceError::Overflow)?,
                };
                if position < *from {
                    continue;
                }
                if !visit(Leaving { position, record })? {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

/// The position after the last leaving record up to `last`: the next
/// leaving record's, or the target's first position.
fn position_after(
    reader: &StepReader<'_>,
    advance: &StepAdvance,
    last: &ResourceArchiveSourcePositionV1,
) -> Result<ResourceArchiveSourcePositionV1, ResourceError> {
    let mut next = None;
    let mut after = last.clone();
    after.ordinal = after.ordinal.saturating_add(1);
    walk_leaving(reader, advance, &after, &mut |leaving| {
        next = Some(leaving.position);
        Ok(false)
    })?;
    Ok(
        next.unwrap_or_else(|| {
            ResourceArchiveSourcePositionV1::first_of(advance.target_revision())
        }),
    )
}

/// The keys of `R`: the pinned keys whose current entry lies in
/// `[cut_in_force, target)`, with their entries, in source order. The pins
/// come in key-digest order, so their lookup paths share the pages
/// `reader` decoded once.
fn carry_range(
    horizon: &ResourceArchiveHorizonStateV1,
    reader: &StepReader<'_>,
    advance: &StepAdvance,
    pins: &ArchivePinSet,
    selected: &BTreeSet<String>,
) -> Result<Vec<(u64, ResourceArchiveLookupEntryV1)>, ResourceError> {
    let mut range = Vec::new();
    for key in pins.pins.keys() {
        // A key that is no lookup digest names no entry.
        if selected.contains(key) || !crate::is_lookup_digest(key) {
            continue;
        }
        let Some(entry) = reader.entry(key)? else {
            continue;
        };
        let revision = horizon.entry_revision(entry.r);
        if revision >= advance.cut_in_force && revision < advance.target_revision() {
            range.push((revision, entry));
        }
    }
    range.sort_by(|(left_r, left), (right_r, right)| {
        (left_r, &left.blob_id, left.ordinal).cmp(&(right_r, &right.blob_id, right.ordinal))
    });
    Ok(range)
}

/// The kept carry set's chunk source on a step of an open advance (CM
/// Design's ruling on the carry set, (a)): the kept leaving entries but
/// `selected`, in source order. It reads nothing.
fn kept_range(
    horizon: &ResourceArchiveHorizonStateV1,
    carry: &ResourceArchiveCarryV1,
    selected: &BTreeSet<String>,
) -> Vec<(u64, ResourceArchiveLookupEntryV1)> {
    let mut range = carry
        .leaving
        .iter()
        .filter(|(key, _)| !selected.contains(*key))
        .map(|(_, entry)| (horizon.entry_revision(entry.r), entry.clone()))
        .collect::<Vec<_>>();
    range.sort_by(|(left_r, left), (right_r, right)| {
        (left_r, &left.blob_id, left.ordinal).cmp(&(right_r, &right.blob_id, right.ordinal))
    });
    range
}

/// Places every key of `keys` (pin keys) against the index for an advance
/// to `target` (CM Design's ruling on the carry set, (a)):
///
/// - leaving: a live entry in `[cut in force, target)`;
/// - staying: a live entry past the range;
/// - unresolved: no live entry, a stale one, or a key that is no lookup
///   digest.
///
/// A key `kept` already places keeps its place and is not looked up again,
/// so a reconcile reads only the entries of keys pinned since. With `kept`
/// `None` every key is looked up: the recompute.
pub(crate) fn place_pins<'k>(
    horizon: &ResourceArchiveHorizonStateV1,
    reader: &StepReader<'_>,
    target: u64,
    keys: impl IntoIterator<Item = &'k String>,
    kept: Option<&ResourceArchiveCarryV1>,
) -> Result<ResourceArchiveCarryV1, ResourceError> {
    let range = horizon.cut_revision()..target;
    let mut placed = ResourceArchiveCarryV1::default();
    for key in keys {
        if let Some(kept) = kept {
            if let Some(entry) = kept.leaving.get(key) {
                placed.leaving.insert(key.clone(), entry.clone());
                continue;
            }
            if kept.staying.contains(key) {
                placed.staying.insert(key.clone());
                continue;
            }
            if kept.unresolved.contains(key) {
                placed.unresolved.insert(key.clone());
                continue;
            }
        }
        let entry = if crate::is_lookup_digest(key) {
            reader.entry(key)?
        } else {
            None
        };
        match entry {
            Some(entry) if !horizon.is_stale(entry.r) => {
                if range.contains(&horizon.entry_revision(entry.r)) {
                    placed.leaving.insert(key.clone(), entry);
                } else {
                    placed.staying.insert(key.clone());
                }
            }
            _ => {
                placed.unresolved.insert(key.clone());
            }
        }
    }
    Ok(placed)
}

/// A step's budget as it is spent.
struct Spend {
    budget: ResourceArchiveStepBudgetV1,
    read: u64,
    write: u64,
    /// Whether the step took a unit that did not fit what was left: the
    /// progress rule (§5; deviation 5), reported by
    /// [`ResourceArchiveStepEstimateV1::forced`].
    forced: bool,
    /// The bytes read for the one unit the step turned down, charged as
    /// read, and the unit's kind: the reads the step made to size the unit
    /// before leaving it for the next step (CM Design ruling, G-140 run 4
    /// point 3, (a), 2026-12-11). A step turns down at most one unit: once
    /// it has, no later part reads anything.
    declined: Option<(u64, ResourceArchiveDeclinedUnitV1)>,
}

impl Spend {
    fn fits(&self, read: u64, write: u64) -> bool {
        self.budget
            .max_read_bytes
            .is_none_or(|limit| self.read + read <= limit)
            && self
                .budget
                .max_write_bytes
                .is_none_or(|limit| self.write + write <= limit)
    }

    /// Whether `write` more bytes fit the write limit, whatever was read.
    fn fits_write(&self, write: u64) -> bool {
        self.budget
            .max_write_bytes
            .is_none_or(|limit| self.write + write <= limit)
    }

    fn take(&mut self, read: u64, write: u64) {
        if !self.fits(read, write) {
            self.forced = true;
        }
        self.read += read;
        self.write += write;
    }

    /// Turns down the unit whose sizing read `peeked` bytes: the read is
    /// charged, the unit is not taken, and the step reads nothing more.
    fn decline(&mut self, peeked: u64, unit: ResourceArchiveDeclinedUnitV1) {
        self.read += peeked;
        self.declined = Some((peeked, unit));
    }

    /// Whether the step may still read: it has turned no unit down.
    fn open(&self) -> bool {
        self.declined.is_none()
    }
}

/// The bytes `reader` loads for the index path of `key_digest`: the pages
/// from the head directory's lookup root to its leaf not yet loaded this
/// step, read exactly (CM Design ruling, G-140 run 4 point 2). The commit's
/// own lookup edit reads the same path again, from the same memo.
fn lookup_path_read(reader: &StepReader<'_>, key_digest: &str) -> Result<u64, ResourceError> {
    let before = reader.loaded_bytes();
    reader.entry(key_digest)?;
    Ok(reader.loaded_bytes() - before)
}

fn record_bytes(record: &ResourceTerminalArchiveRecordV1) -> Result<u64, ResourceError> {
    serde_json::to_vec(record)
        .map(|bytes| bytes.len() as u64)
        .map_err(|error| ResourceError::InvalidDefinition(error.to_string()))
}

impl ResourceState {
    /// Prepares the next horizon step of this root's archive (G-140, §5):
    /// the previous receipt, a chunk of the open advance's carry, its filter
    /// build, the open prune pass, then hot candidates up to
    /// `candidate_limit`, each part in what `budget` leaves.
    ///
    /// With no advance open and `open`, it opens one at the line drawn from
    /// `now − min_age`; `cut` is `None` for the default (the previous line
    /// when it is a legal cut, else the cut in force) or the host's choice.
    /// With an advance open, `cut` must be `None` or its target. `pins` is
    /// [`canwu_api::Canwu::archive_pins`] of
    /// [`RESOURCE_ARCHIVE_PIN_ARCHIVE`]. Only an opening step reads it,
    /// looking up every pin's entry; a later step of the advance takes its
    /// chunk from the advance's kept carry set
    /// ([`ResourceArchiveAdvanceV1::carry`]) and reads no pin's entry.
    ///
    /// Returns `Ok(None)` when nothing is due: no advance open, none to open
    /// (`open` is `false`, or no forward line can be drawn), and no prune
    /// pass open. Enqueue the step with [`crate::enqueue_resource_archive`],
    /// after the previous step's retention acknowledgement, so that one step
    /// applies a boundary.
    ///
    /// The budget is a target, not a bound: the step always takes its first
    /// unit (the opening's line search and its pins' lookups, the first
    /// carry blob, the first leaving record or leaf of the build and prune)
    /// even when it does not fit, so a step can pass a limit by one such
    /// unit. It sizes a unit by reading it, so a unit it then turns down
    /// was read: its bytes are charged, the step reads nothing more, and
    /// the read limit is passed by at most that one blob, lookup path or
    /// leaf (see [`ResourceArchiveStepBudgetV1::max_read_bytes`]). Every
    /// read is charged exactly; filter-page writes as the filter extension
    /// counts them; lookup-path rewrites are estimates (§5).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_resource_archive_horizon(
        &self,
        candidate_limit: usize,
        budget: ResourceArchiveStepBudgetV1,
        open: bool,
        store: &dyn ResourceArchiveStore,
        now: SimTime,
        cut: Option<u64>,
        pins: &ArchivePinSet,
    ) -> Result<Option<PreparedResourceArchiveBatchV1>, ResourceError> {
        Ok(self
            .prepare_resource_archive_horizon_estimated(
                candidate_limit,
                budget,
                open,
                store,
                now,
                cut,
                pins,
            )?
            .map(|(prepared, _)| prepared))
    }

    /// [`Self::prepare_resource_archive_horizon`] with the prepare's own
    /// budget accounting of the step ([`ResourceArchiveStepEstimateV1`]).
    ///
    /// **Diagnostic only, not a host contract** (G-140, CM Design's D4 and
    /// D2 (5)): the benchmark harness prints the estimate beside the bytes a
    /// step's enqueue really read and wrote, and marks the steps that took
    /// a unit over the budget. It may change or go in any release.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn prepare_resource_archive_horizon_estimated(
        &self,
        candidate_limit: usize,
        budget: ResourceArchiveStepBudgetV1,
        open: bool,
        store: &dyn ResourceArchiveStore,
        now: SimTime,
        cut: Option<u64>,
        pins: &ArchivePinSet,
    ) -> Result<
        Option<(
            PreparedResourceArchiveBatchV1,
            ResourceArchiveStepEstimateV1,
        )>,
        ResourceError,
    > {
        let Some(limits) = self.limits.archive_horizon else {
            return Err(invalid_input(
                "a resource archive horizon step needs the horizon limit",
            ));
        };
        budget.validate()?;
        if candidate_limit == 0 || candidate_limit > self.limits.max_archive_candidates {
            return Err(ResourceError::LimitExceeded(
                "resource archive candidate budget is invalid".to_owned(),
            ));
        }
        if !self.hot_terminal_records_attached() {
            return Err(invalid_input(
                "a resource archive horizon step is prepared from the whole root",
            ));
        }
        if pins.archive != RESOURCE_ARCHIVE_PIN_ARCHIVE {
            return Err(invalid_input("the pins are not the resource archive's"));
        }
        let Some(horizon) = &self.archive_horizon else {
            return Ok(None);
        };
        let reader = StepReader::new(self, store);
        let mut opening = None;
        let advance = match &horizon.advance {
            Some(advance) => {
                if cut.is_some_and(|cut| cut != advance.cut_revision()) {
                    return Err(invalid_input("the cut of an open advance is its target"));
                }
                Some(StepAdvance {
                    cut_in_force: horizon.cut_revision(),
                    target: advance.cut.clone(),
                    cursor: advance.build_cursor.clone(),
                    staged_root: advance.staged_filter_root.clone(),
                    staged_count: advance.staged_filter_count,
                })
            }
            None if open => {
                let mut search = LineSearch::new(self, horizon, &reader);
                let drawn = match aged_before(now, limits.min_age) {
                    Some(before) => draw_line(&mut search, before)?,
                    None => None,
                };
                match drawn {
                    None => None,
                    Some((line, previous)) => {
                        let target_revision = match cut {
                            Some(cut) if cut_is_legal(horizon, cut) => cut,
                            Some(_) => {
                                return Err(invalid_input(
                                    "the requested cut is not a legal target",
                                ));
                            }
                            None if horizon.line.is_some()
                                && cut_is_legal(horizon, horizon.line_revision()) =>
                            {
                                horizon.line_revision()
                            }
                            None => horizon.cut_revision(),
                        };
                        let target = if target_revision == horizon.cut_revision() {
                            horizon.cut.clone()
                        } else {
                            Some(search.point(target_revision)?.ok_or_else(|| {
                                invalid_input("the target cut's receipt is not in the window")
                            })?)
                        };
                        opening = Some(ResourceArchiveHorizonOpenV1 {
                            before: line.before,
                            line_revision: line.point.revision,
                            line_receipt_sequence: line.point.receipt_sequence,
                            line_previous_receipt_sequence: previous,
                            cut_revision: target_revision,
                            cut_receipt_sequence: target
                                .as_ref()
                                .map(|point| point.receipt_sequence),
                        });
                        Some(StepAdvance {
                            cut_in_force: horizon.cut_revision(),
                            target,
                            cursor: ResourceArchiveSourcePositionV1::first_of(
                                horizon.cut_revision(),
                            ),
                            staged_root: horizon.filter_root.clone(),
                            staged_count: horizon.filter_count,
                        })
                    }
                }
            }
            None => None,
        };
        if advance.is_none() && horizon.prune.is_none() {
            return Ok(None);
        }
        let mut spend = Spend {
            budget,
            read: 0,
            write: 0,
            forced: false,
            declined: None,
        };
        // The assembly reads the line's receipt, and a moving cut's, through
        // the window's lookup index, where the line search found them by the
        // commits' membership pages: read them here the same way, so that
        // their lookup paths are charged with the opening (G-140 run 7).
        if let Some(open) = &opening {
            receipt_by_sequence(self, &reader, open.line_receipt_sequence)?;
            if open.cut_revision != horizon.cut_revision()
                && let Some(sequence) = open.cut_receipt_sequence
            {
                receipt_by_sequence(self, &reader, sequence)?;
            }
        }
        // 0. The opening's line search and receipt reads: the step's first
        // unit, always taken (review r1a, R2).
        spend.take(reader.loaded_bytes(), 0);
        // 1. The previous receipt.
        let previous_receipt = self
            .archive_maintenance_receipts
            .values()
            .filter(|receipt| {
                receipt.disposition == ResourceArchiveMaintenanceDispositionV1::Applied
                    && Some(&receipt.directory_root) == self.archive_head.directory_root.as_ref()
            })
            .map(|receipt| receipt.sequence)
            .next()
            .ok_or_else(|| invalid_input("the head commit's receipt is not hot"))?;
        let receipt_key = ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(previous_receipt);
        if self
            .terminal_archive_candidates
            .get(&previous_receipt)
            .is_none_or(|key| key != &receipt_key)
        {
            return Err(invalid_input(
                "the head commit's receipt is not a candidate",
            ));
        }
        let mut selected = vec![(previous_receipt, receipt_key.clone())];
        let receipt_digest = crate::resource_archive_lookup_key_digest(&receipt_key)?;
        // Every selected or carried key's lookup path is read exactly
        // (CM Design ruling, G-140 run 4 point 2); the receipt's is taken
        // with it.
        spend.take(
            lookup_path_read(&reader, &receipt_digest)?,
            record_bytes(&self.terminal_archive_record(&receipt_key, previous_receipt)?)?
                + lookup_bytes_per_key(),
        );
        let mut selected_digests = BTreeSet::from([receipt_digest]);
        // 2. The carry chunk.
        let mut carried = Vec::new();
        let mut range_left = 0_usize;
        if let Some(advance) = &advance {
            // `R`: on a step of an open advance, the kept carry set's
            // leaving entries, which need no pin lookup (CM Design's ruling
            // on the carry set, (a)). The opening step has no kept set yet:
            // its pins' index lookups are read whatever the chunk takes,
            // charged as one unit, always taken (review r1a, R2); lookup
            // pages the line search already read are not charged again.
            // Either way each carried key's lookup path is read and charged
            // exactly with its blob (CM Design ruling, G-140 run 4 point 2):
            // the assembly checks the key's pre-commit entry and the commit
            // rewrites the path.
            let range = if let Some(open) = &horizon.advance {
                kept_range(horizon, &open.carry, &selected_digests)
            } else {
                let looked_up = reader.loaded_bytes();
                let range = carry_range(horizon, &reader, advance, pins, &selected_digests)?;
                spend.take(reader.loaded_bytes() - looked_up, 0);
                range
            };
            let mut index = 0;
            'blobs: while index < range.len() {
                if carried.len() >= budget.max_records as usize {
                    break;
                }
                let blob_id = &range[index].1.blob_id;
                let end = range[index..]
                    .iter()
                    .position(|(_, entry)| &entry.blob_id != blob_id)
                    .map_or(range.len(), |offset| index + offset);
                // The keys of this blob the step could take.
                let room = budget.max_records as usize - carried.len();
                let unit_end = end.min(index + room);
                // The first carry blob is always taken (the progress rule),
                // unless a unit the step had to take (the opening's lookups)
                // already passed a limit: a step passes a limit by one such
                // unit, never two (G-140 fix pass 3).
                let forced = carried.is_empty() && !spend.forced;
                // The unit is the blob and its keys' lookup paths, sized by
                // reading them: the blob first, then each path, so a unit
                // turned down was read at most one blob or one path past the
                // limit (CM Design ruling, G-140 run 4 point 3, (a)). A blob
                // or path this step read already costs nothing.
                let before = reader.loaded_bytes();
                let (blob, _) = reader.blob(blob_id)?;
                if !forced && !spend.fits(reader.loaded_bytes() - before, 0) {
                    spend.decline(
                        reader.loaded_bytes() - before,
                        ResourceArchiveDeclinedUnitV1::CarryBlob,
                    );
                    break;
                }
                for (_, entry) in &range[index..unit_end] {
                    reader.entry(&entry.key_digest)?;
                    if !forced && !spend.fits(reader.loaded_bytes() - before, 0) {
                        spend.decline(
                            reader.loaded_bytes() - before,
                            ResourceArchiveDeclinedUnitV1::CarryBlob,
                        );
                        break 'blobs;
                    }
                }
                spend.take(reader.loaded_bytes() - before, 0);
                for (_, entry) in &range[index..unit_end] {
                    let record = blob
                        .records
                        .get(usize::from(entry.ordinal))
                        .cloned()
                        .ok_or_else(|| {
                            invalid_input("a pinned entry's ordinal is outside its blob")
                        })?;
                    let write = record_bytes(&record)? + lookup_bytes_per_key();
                    // The blob and its paths are read already: only the
                    // write limit can end the chunk inside it, so a unit
                    // over the read limit is carried whole (S26).
                    if !(carried.is_empty() || spend.fits_write(write)) {
                        break 'blobs;
                    }
                    spend.take(0, write);
                    carried.push(record.key.clone());
                    index += 1;
                }
                // A blob is taken whole or not at all, except at the limits.
                if index < end {
                    break;
                }
            }
            range_left = range.len() - carried.len();
        }
        // 3. The filter build.
        let mut build_to = None;
        if let Some(advance) = &advance
            && spend.open()
            && !advance.build_done(&advance.cursor)
        {
            let mut last = None;
            let mut stopped = false;
            // The first leaving record is forced only if no unit was taken
            // and none passed a limit (the progress rule, one unit a step).
            let mut progressed = !carried.is_empty() || spend.forced;
            // Each leaving record is sized exactly (code review r2, m1 and
            // m2): the bytes the walk loads for it (the commit directories
            // of the range, its blob unless read already) and the filter
            // pages its key's insert reads, from the store through the
            // reader, and the bytes the filter extension will write for it.
            // The extension here is the one the assembly repeats on the same
            // keys, so it reads the same pages. A record turned down charges
            // what was read to size it (CM Design ruling, G-140 run 4 point
            // 3, (a)).
            let mut extension = FilterExtension::new(
                &reader,
                advance.staged_root.as_deref(),
                horizon.filter_root.as_deref(),
            );
            let mut taken_at = reader.loaded_bytes();
            walk_leaving(&reader, advance, &advance.cursor, &mut |leaving| {
                let written_before = extension.write_bytes;
                if let Some(entry) = leaving_entry(leaving.record)? {
                    extension.insert(entry)?;
                }
                let read = reader.loaded_bytes() - taken_at;
                let write = extension.write_bytes.saturating_sub(written_before);
                if progressed && !spend.fits(read, write) {
                    stopped = true;
                    spend.decline(read, ResourceArchiveDeclinedUnitV1::LeavingRecord);
                    return Ok(false);
                }
                progressed = true;
                spend.take(read, write);
                taken_at = reader.loaded_bytes();
                last = Some(leaving.position);
                Ok(true)
            })?;
            let walked_to = last
                .as_ref()
                .map(|last| position_after(&reader, advance, last))
                .transpose()?;
            // What the walk read past its last record: the commit
            // directories of a range with nothing left to enter (the walk
            // reads them before any blob). Charged as the step's finishing
            // unit, or turned down with the build left unfinished.
            let trailing = reader.loaded_bytes() - taken_at;
            if !stopped && trailing > 0 {
                if progressed && !spend.fits(trailing, 0) {
                    stopped = true;
                    spend.decline(trailing, ResourceArchiveDeclinedUnitV1::LeavingRecord);
                } else {
                    spend.take(trailing, 0);
                }
            }
            if walked_to.is_some() {
                build_to = walked_to;
            } else if !stopped && advance.target.is_some() {
                // Nothing leaves at or after the cursor: the build is done.
                // A walk the budget stopped before its first record builds
                // nothing this step (before, it was taken for a finished
                // walk, and the assembly built the whole range uncharged).
                build_to = Some(ResourceArchiveSourcePositionV1::first_of(
                    advance.target_revision(),
                ));
            }
        }
        // 4. The prune.
        let mut prune_to = None;
        if let Some(pass) = &horizon.prune
            && spend.open()
            && let Some(root) = &self.archive_head.directory_root
        {
            let directory = reader.directory(root)?;
            let mut pruned = 0_usize;
            let mut last_key = None;
            let forced = advance.is_none();
            let mut progressed = false;
            // What the walk had read when it last took a leaf: a leaf turned
            // down charges the pages read to reach it (CM Design ruling,
            // G-140 run 4 point 3, (a)).
            let mut taken_at = reader.loaded_bytes();
            let ended = crate::walk_lookup_leaves(
                &reader,
                &directory.lookup_root,
                pass.cursor.as_deref(),
                &mut |page, bytes| {
                    let stale = page
                        .entries
                        .iter()
                        .filter(|entry| {
                            pass.cursor
                                .as_ref()
                                .is_none_or(|cursor| &entry.key_digest > cursor)
                                && horizon.entry_revision(entry.r) < pass.cut_revision
                        })
                        .count();
                    let write = if stale > 0 {
                        bytes as u64 + lookup_bytes_per_leaf()
                    } else {
                        0
                    };
                    // The leaf and the interior pages read to reach it,
                    // exactly; 0 for pages this step read already.
                    let read = reader.loaded_bytes() - taken_at;
                    if ((progressed || !forced) && !spend.fits(read, write))
                        || pruned + stale > MAX_RESOURCE_ARCHIVE_PRUNE_KEYS
                    {
                        spend.decline(read, ResourceArchiveDeclinedUnitV1::PruneLeaf);
                        return Ok(false);
                    }
                    progressed = true;
                    spend.take(read, write);
                    taken_at = reader.loaded_bytes();
                    pruned += stale;
                    if let Some(entry) = page.entries.last() {
                        last_key = Some(entry.key_digest.clone());
                    }
                    Ok(true)
                },
            )?;
            if ended {
                prune_to = Some(None);
            } else if let Some(last_key) = last_key
                && pass.cursor.as_ref().is_none_or(|cursor| &last_key > cursor)
            {
                prune_to = Some(Some(last_key));
            }
        }
        // 5. `selected` beyond the previous receipt.
        let room = candidate_limit.min(crate::MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS);
        for (sequence, key) in &self.terminal_archive_candidates {
            if selected.len() >= room || !spend.open() {
                break;
            }
            if *sequence == previous_receipt {
                continue;
            }
            let write = record_bytes(&self.terminal_archive_record(key, *sequence)?)?
                + lookup_bytes_per_key();
            if !spend.fits(0, write) {
                break;
            }
            // Its lookup path, read exactly to size it (CM Design ruling,
            // G-140 run 4 point 2); a path that does not fit is the step's
            // one unit turned down (point 3).
            let digest = crate::resource_archive_lookup_key_digest(key)?;
            let read = lookup_path_read(&reader, &digest)?;
            if !spend.fits(read, write) {
                spend.decline(read, ResourceArchiveDeclinedUnitV1::SelectedKey);
                break;
            }
            spend.take(read, write);
            selected.push((*sequence, key.clone()));
            selected_digests.insert(digest);
        }
        selected.sort_by_key(|(sequence, _)| *sequence);
        // 6. The close.
        let closes = advance.as_ref().is_some_and(|advance| {
            range_left == 0 && advance.build_done(build_to.as_ref().unwrap_or(&advance.cursor))
        });
        let plan = StepPlan {
            selected,
            carried,
            open: opening,
            build_to,
            prune_to,
            closes,
        };
        let estimate = ResourceArchiveStepEstimateV1 {
            read_bytes: spend.read,
            write_bytes: spend.write,
            forced: spend.forced,
            declined_read_bytes: spend.declined.map_or(0, |(bytes, _)| bytes),
            declined_unit: spend.declined.map(|(_, unit)| unit),
        };
        self.assemble_horizon_step(&reader, &plan)
            .map(|prepared| Some((prepared, estimate)))
    }

    /// Assembles the horizon step `plan` fixes: the carried copies, the
    /// filter build, the prune and the directory. The prepare and the
    /// enqueue's check both call it, so a step is a function of its plan,
    /// the state and the store. Every source blob and lookup page is
    /// decoded once through `reader`, whatever number of keys it serves
    /// (review r1a, R1 and R4).
    pub(crate) fn assemble_horizon_step(
        &self,
        reader: &StepReader<'_>,
        plan: &StepPlan,
    ) -> Result<PreparedResourceArchiveBatchV1, ResourceError> {
        let store: &dyn ResourceArchiveStore = reader;
        let horizon = self
            .archive_horizon
            .as_ref()
            .ok_or_else(|| invalid_input("a horizon step needs a horizon state"))?;
        if plan.carried.len() > MAX_RESOURCE_ARCHIVE_CARRY_RECORDS {
            return Err(invalid_input("a horizon step carries more than its room"));
        }
        // The advance the step works on.
        let advance = match (&horizon.advance, &plan.open) {
            (Some(_), Some(_)) => {
                return Err(invalid_input("an advance is already open"));
            }
            (Some(advance), None) => Some(StepAdvance {
                cut_in_force: horizon.cut_revision(),
                target: advance.cut.clone(),
                cursor: advance.build_cursor.clone(),
                staged_root: advance.staged_filter_root.clone(),
                staged_count: advance.staged_filter_count,
            }),
            (None, Some(open)) => {
                let target = if open.cut_revision == horizon.cut_revision() {
                    horizon.cut.clone()
                } else {
                    let sequence = open
                        .cut_receipt_sequence
                        .ok_or_else(|| invalid_input("a moving cut names its receipt"))?;
                    let receipt = receipt_by_sequence(self, store, sequence)?
                        .ok_or_else(|| invalid_input("the cut's receipt is not in the window"))?;
                    Some(
                        commit_point(&receipt, open.cut_revision).ok_or_else(|| {
                            invalid_input("the cut's receipt is not its commit's")
                        })?,
                    )
                };
                Some(StepAdvance {
                    cut_in_force: horizon.cut_revision(),
                    target,
                    cursor: ResourceArchiveSourcePositionV1::first_of(horizon.cut_revision()),
                    staged_root: horizon.filter_root.clone(),
                    staged_count: horizon.filter_count,
                })
            }
            (None, None) => None,
        };
        if advance.is_none() && (!plan.carried.is_empty() || plan.build_to.is_some() || plan.closes)
        {
            return Err(invalid_input(
                "a step with no advance carries, builds or closes",
            ));
        }
        // The line of an opening step.
        let line = match &plan.open {
            Some(open) => {
                let receipt = receipt_by_sequence(self, store, open.line_receipt_sequence)?
                    .ok_or_else(|| invalid_input("the line's receipt is not in the window"))?;
                Some(ResourceArchiveLineV1 {
                    point: commit_point(&receipt, open.line_revision)
                        .ok_or_else(|| invalid_input("the line's receipt is not its commit's"))?,
                    before: open.before,
                })
            }
            None => horizon.line.clone(),
        };
        // The carried copies, read from their source blobs.
        let mut carried = Vec::with_capacity(plan.carried.len());
        let mut seen = BTreeSet::new();
        let mut last_order = None;
        for key in &plan.carried {
            let digest = crate::resource_archive_lookup_key_digest(key)?;
            let advance = advance
                .as_ref()
                .ok_or_else(|| invalid_input("no advance"))?;
            let entry = reader
                .entry(&digest)?
                .ok_or_else(|| invalid_input("a carried key is not in the index"))?;
            let revision = horizon.entry_revision(entry.r);
            if revision < advance.cut_in_force || revision >= advance.target_revision() {
                return Err(invalid_input("a carried key is not behind the target cut"));
            }
            let order = (revision, entry.blob_id.clone(), entry.ordinal);
            if !seen.insert(digest) || last_order.as_ref().is_some_and(|last| *last >= order) {
                return Err(invalid_input(
                    "carried keys repeat or are out of source order",
                ));
            }
            last_order = Some(order);
            carried.push(reader.record(&entry, Some(key))?);
        }
        // The build.
        let mut build = None;
        let mut filter_pages = BTreeMap::new();
        let mut superseded_filter_pages = BTreeSet::new();
        let mut staged = advance
            .as_ref()
            .map(|advance| (advance.staged_root.clone(), advance.staged_count));
        if let Some(to) = &plan.build_to {
            let advance = advance
                .as_ref()
                .ok_or_else(|| invalid_input("no advance"))?;
            if *to <= advance.cursor
                || *to > ResourceArchiveSourcePositionV1::first_of(advance.target_revision())
            {
                return Err(invalid_input("the build does not move its cursor forward"));
            }
            let mut extension = FilterExtension::new(
                store,
                advance.staged_root.as_deref(),
                horizon.filter_root.as_deref(),
            );
            let mut entries: Vec<FilterEntry> = Vec::new();
            walk_leaving(reader, advance, &advance.cursor, &mut |leaving| {
                if leaving.position >= *to {
                    return Ok(false);
                }
                if let Some(entry) = leaving_entry(leaving.record)? {
                    entries.push(entry);
                }
                Ok(true)
            })?;
            for entry in entries {
                extension.insert(entry)?;
            }
            let result = extension.finish()?;
            let count = advance.staged_count + result.added;
            filter_pages = result.pages;
            superseded_filter_pages = result.superseded_staged;
            build = Some(ResourceArchiveFilterBuildV1 {
                from: advance.cursor.clone(),
                to: to.clone(),
                staged_root: result.root.clone(),
                staged_count: count,
            });
            staged = Some((result.root, count));
        }
        if plan.closes {
            let advance = advance
                .as_ref()
                .ok_or_else(|| invalid_input("no advance"))?;
            let cursor = plan.build_to.as_ref().unwrap_or(&advance.cursor);
            if !advance.build_done(cursor) {
                return Err(invalid_input("a step closes before its build is done"));
            }
        }
        // The prune.
        let mut pruned = Vec::new();
        let mut prune_walk = None;
        if let Some(to) = &plan.prune_to {
            let pass = horizon
                .prune
                .as_ref()
                .ok_or_else(|| invalid_input("a step prunes with no pass open"))?;
            if let (Some(to), Some(from)) = (to, &pass.cursor)
                && to <= from
            {
                return Err(invalid_input("the prune does not move its cursor forward"));
            }
            if let Some(root) = &self.archive_head.directory_root {
                let directory = reader.directory(root)?;
                crate::walk_lookup_leaves(
                    store,
                    &directory.lookup_root,
                    pass.cursor.as_deref(),
                    &mut |page, _| {
                        for entry in &page.entries {
                            if pass
                                .cursor
                                .as_ref()
                                .is_some_and(|cursor| &entry.key_digest <= cursor)
                            {
                                continue;
                            }
                            if to.as_ref().is_some_and(|to| &entry.key_digest > to) {
                                return Ok(false);
                            }
                            if horizon.entry_revision(entry.r) < pass.cut_revision {
                                pruned.push(entry.key_digest.clone());
                            }
                        }
                        Ok(true)
                    },
                )?;
            }
            if pruned.len() > MAX_RESOURCE_ARCHIVE_PRUNE_KEYS {
                return Err(invalid_input("a step prunes more than its room"));
            }
            prune_walk = Some(ResourcePruneWalk {
                from: pass.cursor.clone(),
                to: to.clone(),
            });
        }
        if advance.is_none() && prune_walk.is_none() {
            return Err(invalid_input("a horizon step with nothing to do"));
        }
        // The horizon after the step, as its directory records it.
        let (cut, filter_root, filter_count, staged_after) = if plan.closes {
            let advance = advance
                .as_ref()
                .ok_or_else(|| invalid_input("no advance"))?;
            let (root, count) = staged.clone().unwrap_or((None, 0));
            (advance.target.clone(), root, count, None)
        } else {
            (
                horizon.cut.clone(),
                horizon.filter_root.clone(),
                horizon.filter_count,
                staged.as_ref().and_then(|(root, _)| root.clone()),
            )
        };
        let directory_horizon = ResourceArchiveDirectoryHorizonV1 {
            line,
            cut,
            filter_root,
            filter_count,
            staged_filter_root: staged_after,
        };
        let extras = BatchExtras {
            carried,
            pruned: pruned.clone(),
            filter_pages,
            superseded_filter_pages,
            directory_horizon: Some(directory_horizon),
            horizon: Some(ResourceArchiveHorizonCommitV1 {
                open: plan.open.clone(),
                build,
                pruned,
                prune_walk,
                closes: plan.closes,
            }),
        };
        self.build_archive_batch(plan.selected.clone(), store, extras)
    }

    /// The enqueue's check of a horizon step (S15): the plan's parts are
    /// recomputed from this state and the store, and the step must equal the
    /// assembly of its plan. It cannot check that the chunk is the canonical
    /// prefix of `R` or that `closes` is right: those depend on the pins,
    /// which the boundary checks.
    pub(crate) fn check_horizon_step(
        &self,
        store: &dyn ResourceArchiveStore,
        prepared: &PreparedResourceArchiveBatchV1,
    ) -> Result<(), ResourceError> {
        let plan = StepPlan::of(self, prepared)?;
        let horizon = self
            .archive_horizon
            .as_ref()
            .ok_or_else(|| invalid_input("a horizon step needs a horizon state"))?;
        if !self.hot_terminal_records_attached() {
            return Err(invalid_input(
                "a resource archive horizon step is checked against the whole root",
            ));
        }
        // The previous receipt is selected.
        if !plan.selected.iter().any(|(_, key)| {
            matches!(key, ResourceTerminalRecordKeyV1::ArchiveMaintenanceReceipt(sequence)
                if self.archive_maintenance_receipts.get(sequence).is_some_and(|receipt|
                    Some(&receipt.directory_root) == self.archive_head.directory_root.as_ref()))
        }) || plan.selected.len() > crate::MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS
        {
            return Err(invalid_input(
                "a horizon step selects the previous receipt and at most its room",
            ));
        }
        let reader = StepReader::new(self, store);
        // The line and the cut of an opening step: the apply's checks
        // against the receipts it names, not a walk of the window (review
        // r1a, R2). Commit dates never fall as revisions rise, so the line
        // that passes is the one the prepare draws at `before`.
        if let Some(open) = &plan.open
            && check_opening(self, horizon, &reader, open)?.is_err()
        {
            return Err(invalid_input(
                "the step's line or cut is not the canonical one",
            ));
        }
        if &self.assemble_horizon_step(&reader, &plan)? != prepared {
            return Err(invalid_input(
                "resource archive horizon step differs from its canonical assembly",
            ));
        }
        Ok(())
    }
}

type ResourcePruneWalk = ResourceArchivePruneWalkV1;

/// What a horizon step does to the root once its checks pass.
#[derive(Clone, Debug)]
pub(crate) struct HorizonEffect {
    line: Option<ResourceArchiveLineV1>,
    /// The opened advance's target, when the step opens one: the target is
    /// optional (`None` is the "nothing" cut, S39).
    #[allow(clippy::option_option)]
    opened: Option<Option<ResourceArchiveCommitPointV1>>,
    /// On a close: the pins in no window entry, dangling unless hot.
    pub(crate) unresolved_pins: Option<Vec<String>>,
}

/// The parsed participant of a pin collection error.
fn pins_unavailable(error: &CanwuError) -> ResourceArchiveHorizonRefusalV1 {
    let plugin = error
        .message
        .strip_prefix(canwu_api::ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX)
        .and_then(|rest| rest.split_once(": "))
        .map_or_else(String::new, |(plugin, _)| plugin.to_owned());
    let code = serde_json::to_value(&error.code)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    ResourceArchiveHorizonRefusalV1::PinsUnavailable { plugin, code }
}

/// The checks a boundary makes in state before it applies a horizon step
/// (§5, steps 1-4), against the pre-commit root and index. A failed check is
/// the step's refusal, recorded as a stale commit.
pub(crate) fn check_horizon_commit(
    state: &ResourceState,
    store: &dyn ResourceArchiveStore,
    commit: &VerifiedResourceArchiveCommitV1,
    at: SimTime,
    pins: &mut dyn FnMut() -> Result<ArchivePinSet, CanwuError>,
) -> Result<Result<HorizonEffect, ResourceArchiveHorizonRefusalV1>, CanwuError> {
    use ResourceArchiveHorizonRefusalV1 as Refusal;
    let error = |error: ResourceError| crate::resource_canwu_error(error);
    // Every index entry, directory and blob the checks read is decoded
    // once per apply (review r1a, R4).
    let reader = StepReader::new(state, store);
    let (Some(limits), Some(step), Some(horizon)) = (
        state.limits.archive_horizon,
        commit.horizon.as_ref(),
        state.archive_horizon.as_ref(),
    ) else {
        return Ok(Err(Refusal::AdvanceMisplaced));
    };
    // 1. The handle rule.
    if state
        .archive_retention_handles
        .keys()
        .any(|id| id != &commit.retention.id)
        || state.archive_maintenance_receipts.values().any(|receipt| {
            receipt.disposition == ResourceArchiveMaintenanceDispositionV1::RejectedStale
        })
    {
        return Ok(Err(Refusal::HandleOpen));
    }
    // 2. The advance.
    let works = !commit.carried.is_empty() || step.build.is_some() || step.closes;
    if (step.open.is_some() && horizon.advance.is_some())
        || (works && horizon.advance.is_none() && step.open.is_none())
    {
        return Ok(Err(Refusal::AdvanceMisplaced));
    }
    if step.open.is_none() && horizon.advance.is_none() && horizon.prune.is_none() {
        return Ok(Err(Refusal::PruneMisplaced));
    }
    let mut effect = HorizonEffect {
        line: None,
        opened: None,
        unresolved_pins: None,
    };
    let (cut_in_force, target) = match (&step.open, &horizon.advance) {
        (Some(open), _) => {
            let aged = aged_before(at, limits.min_age).is_some_and(|limit| open.before <= limit);
            if !aged {
                return Ok(Err(Refusal::LineNotAged));
            }
            let (line, target) =
                match check_opening(state, horizon, &reader, open).map_err(error)? {
                    Ok(checked) => checked,
                    Err(refusal) => return Ok(Err(refusal)),
                };
            effect.line = Some(line);
            effect.opened = Some(target.clone());
            (
                horizon.cut_revision(),
                Some((
                    target,
                    ResourceArchiveSourcePositionV1::first_of(horizon.cut_revision()),
                )),
            )
        }
        (None, Some(advance)) => (
            horizon.cut_revision(),
            Some((advance.cut.clone(), advance.build_cursor.clone())),
        ),
        (None, None) => (horizon.cut_revision(), None),
    };
    // 3. The step.
    if commit.carried.len() > MAX_RESOURCE_ARCHIVE_CARRY_RECORDS {
        return Ok(Err(Refusal::CarriedNotBehindCut {
            key: commit.carried[MAX_RESOURCE_ARCHIVE_CARRY_RECORDS].clone(),
        }));
    }
    let target_revision = target
        .as_ref()
        .map_or(1, |(cut, _)| cut.as_ref().map_or(1, |cut| cut.revision));
    let mut carried_digests = BTreeSet::new();
    for key in &commit.carried {
        let digest = crate::resource_archive_lookup_key_digest(key).map_err(error)?;
        let entry = reader.entry(&digest).map_err(error)?;
        let behind = entry.is_some_and(|entry| {
            let revision = horizon.entry_revision(entry.r);
            revision >= cut_in_force && revision < target_revision
        });
        if !behind || target.is_none() {
            return Ok(Err(Refusal::CarriedNotBehindCut { key: key.clone() }));
        }
        carried_digests.insert(digest);
    }
    let mut cursor = target.as_ref().map(|(_, cursor)| cursor.clone());
    if let Some(build) = &step.build {
        let Some(current) = &cursor else {
            return Ok(Err(Refusal::AdvanceMisplaced));
        };
        if &build.from != current
            || build.to <= build.from
            || build.to > ResourceArchiveSourcePositionV1::first_of(target_revision)
        {
            return Ok(Err(Refusal::BuildMisplaced));
        }
        cursor = Some(build.to.clone());
    }
    if let Some(walk) = &step.prune_walk {
        let Some(pass) = &horizon.prune else {
            return Ok(Err(Refusal::PruneMisplaced));
        };
        if walk.from != pass.cursor
            || walk
                .to
                .as_ref()
                .is_some_and(|to| walk.from.as_ref().is_some_and(|from| to <= from))
            || step.pruned.iter().any(|key| {
                walk.from.as_ref().is_some_and(|from| key <= from)
                    || walk.to.as_ref().is_some_and(|to| key > to)
            })
        {
            return Ok(Err(Refusal::PruneMisplaced));
        }
        if step.pruned.len() > MAX_RESOURCE_ARCHIVE_PRUNE_KEYS {
            return Ok(Err(Refusal::PruneExceedsCommit));
        }
        for key in &step.pruned {
            let entry = reader.entry(key).map_err(error)?;
            if entry.is_none_or(|entry| horizon.entry_revision(entry.r) >= pass.cut_revision) {
                return Ok(Err(Refusal::PrunedNotStale { key: key.clone() }));
            }
        }
    } else if !step.pruned.is_empty() {
        return Ok(Err(Refusal::PruneMisplaced));
    }
    // 4. The close, against the pre-commit index.
    if step.closes {
        let Some(cursor) = &cursor else {
            return Ok(Err(Refusal::AdvanceMisplaced));
        };
        if *cursor != ResourceArchiveSourcePositionV1::first_of(target_revision) {
            return Ok(Err(Refusal::BuildIncomplete));
        }
        let pins = match pins() {
            Ok(pins) => pins,
            Err(error) => return Ok(Err(pins_unavailable(&error))),
        };
        let selected: BTreeSet<String> = commit
            .selected
            .iter()
            .map(crate::resource_archive_lookup_key_digest)
            .collect::<Result<_, _>>()
            .map_err(error)?;
        // The kept carry set, reconciled with the pins of this boundary:
        // only a key pinned since the last reconcile is looked up (CM
        // Design's ruling on the carry set, (a)). An advance that opens
        // and closes in one step has none kept: every pin is looked up.
        let kept = horizon.advance.as_ref().map(|advance| &advance.carry);
        let placed =
            place_pins(horizon, &reader, target_revision, pins.pins.keys(), kept).map_err(error)?;
        if let Some(key) = placed
            .leaving
            .keys()
            .find(|key| !selected.contains(*key) && !carried_digests.contains(*key))
        {
            return Ok(Err(Refusal::PinNotCarried {
                key: key.clone(),
                holder: first_holder(&pins.pins[key]),
            }));
        }
        effect.unresolved_pins = Some(
            placed
                .unresolved
                .into_iter()
                .filter(|key| !selected.contains(key) && !carried_digests.contains(key))
                .collect(),
        );
    }
    Ok(Ok(effect))
}

impl ResourceState {
    /// Applies a checked horizon step's effect after its commit applied:
    /// the opened advance, the build and prune cursors, and the close.
    /// Returns the step's chunk number in its advance.
    pub(crate) fn apply_horizon_effect(
        &mut self,
        commit: &VerifiedResourceArchiveCommitV1,
        effect: &HorizonEffect,
    ) -> Result<Option<u32>, ResourceError> {
        let step = commit
            .horizon
            .as_ref()
            .ok_or_else(|| invalid_input("a horizon effect without a step"))?;
        let horizon = self
            .archive_horizon
            .as_mut()
            .ok_or_else(|| invalid_input("a horizon effect without a horizon state"))?;
        if let Some(line) = &effect.line {
            horizon.line = Some(line.clone());
        }
        if let Some(target) = &effect.opened {
            // The kept carry set starts empty: the resource plugin's
            // reconcile in this boundary's report phase places every pin.
            horizon.advance = Some(ResourceArchiveAdvanceV1 {
                cut: target.clone(),
                chunks: 0,
                build_cursor: ResourceArchiveSourcePositionV1::first_of(horizon.cut_revision()),
                staged_filter_root: horizon.filter_root.clone(),
                staged_filter_count: horizon.filter_count,
                carry: ResourceArchiveCarryV1::default(),
            });
        }
        let mut chunk = None;
        if let Some(advance) = &mut horizon.advance {
            advance.chunks = advance
                .chunks
                .checked_add(1)
                .ok_or(ResourceError::Overflow)?;
            chunk = Some(advance.chunks);
            if let Some(build) = &step.build {
                advance.build_cursor = build.to.clone();
                advance.staged_filter_root = build.staged_root.clone();
                advance.staged_filter_count = build.staged_count;
            }
        }
        if let Some(walk) = &step.prune_walk
            && let Some(pass) = &mut horizon.prune
        {
            pass.pruned += step.pruned.len() as u64;
            pass.cursor = walk.to.clone();
            if walk.to.is_none() {
                horizon.prune = None;
            }
        }
        if step.closes
            && let Some(advance) = horizon.advance.take()
        {
            let moved = advance.cut_revision() > horizon.cut_revision();
            horizon.cut = advance.cut;
            horizon.filter_root = advance.staged_filter_root;
            horizon.filter_count = advance.staged_filter_count;
            if moved {
                horizon.prune = Some(ResourceArchivePruneV1 {
                    cut_revision: horizon.cut_revision(),
                    cursor: None,
                    pruned: 0,
                });
            }
        }
        Ok(chunk)
    }

    /// Moves what an applied commit archived or carried to the kept carry
    /// set's staying keys, while an advance stays open (CM Design's ruling
    /// on the carry set, (a)): the commit wrote each a new entry past the
    /// advance's target. A step that opened the advance left the kept set
    /// empty, and one that closed it left none.
    pub(crate) fn carry_after_commit(
        &mut self,
        commit: &VerifiedResourceArchiveCommitV1,
    ) -> Result<(), ResourceError> {
        let Some(carry) = self
            .archive_horizon
            .as_mut()
            .and_then(|horizon| horizon.advance.as_mut())
            .map(|advance| &mut advance.carry)
        else {
            return Ok(());
        };
        if carry.is_empty() {
            return Ok(());
        }
        for key in commit.selected.iter().chain(&commit.carried) {
            let digest = crate::resource_archive_lookup_key_digest(key)?;
            if carry.leaving.remove(&digest).is_some() || carry.unresolved.remove(&digest) {
                carry.staying.insert(digest);
            }
        }
        Ok(())
    }
}

/// The dating a commit applied under the limit adds to its receipt.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReceiptDating {
    pub(crate) applied_at: Option<SimTime>,
    pub(crate) dangling_pins: Option<u64>,
    pub(crate) horizon_refusal: Option<ResourceArchiveHorizonRefusalV1>,
}
