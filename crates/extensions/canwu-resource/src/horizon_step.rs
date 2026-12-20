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

    /// The stored size of an object this reader loaded, 0 for one it has
    /// not loaded or found absent. Reads nothing.
    fn loaded_size(&self, namespace: &str, id: &str) -> u64 {
        self.memo
            .loaded
            .borrow()
            .get(&(namespace.to_owned(), id.to_owned()))
            .and_then(Option::as_ref)
            .map_or(0, |bytes| bytes.len() as u64)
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

/// The encoded size of `value`, as [`crate::store_encoded`] writes it.
fn encoded_len<T: serde::Serialize>(value: &T) -> Result<u64, ResourceError> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len() as u64)
        .map_err(|error| ResourceError::InvalidDefinition(error.to_string()))
}

/// A 64-character id, the length of every content id and digest a commit's
/// objects name: what the planner sizes an object's ids by before they
/// exist.
fn placeholder_id() -> String {
    "0".repeat(64)
}

/// The framing of the objects a horizon step writes, measured once a
/// prepare by encoding empty ones (G-140 hardening H2), so that an object's
/// charge is its encoded size: the framing, then each element and the
/// comma before every element but the first.
struct Frames {
    /// A blob with no records.
    blob: u64,
    /// A membership page with no memberships.
    membership_page: u64,
    /// A temporal page with no entries.
    temporal_page: u64,
    /// A lookup leaf at the empty prefix, without its entries.
    lookup_leaf: u64,
    /// A lookup interior page at the empty prefix, without its children.
    lookup_interior: u64,
    /// One child of an interior page, `"<nibble>":"<page id>"`.
    lookup_child: u64,
    /// The largest directory a step with one blob and no carried copies
    /// can write: every optional field present, every count at its widest.
    directory: u64,
    /// What a directory's carried list adds before its first blob id.
    directory_carried: u64,
    /// One id in a directory's list.
    directory_id: u64,
    /// The largest lookup leaf: the most entries a leaf holds, each at its
    /// widest, at the deepest prefix. What a prune can add to the read-back
    /// of one added key's path (see [`ObjectCharge::fold_reserve`]).
    lookup_leaf_bound: u64,
}

impl Frames {
    fn new() -> Result<Self, ResourceError> {
        let id = placeholder_id();
        let entry = ResourceArchiveLookupEntryV1 {
            key_digest: id.clone(),
            blob_id: id.clone(),
            ordinal: 0,
            r: None,
        };
        let child = BTreeMap::from([("0".to_owned(), id.clone())]);
        // `{}` around the one child.
        let lookup_child = encoded_len(&child)? - 2;
        let point = ResourceArchiveCommitPointV1 {
            revision: u64::MAX,
            receipt_sequence: u64::MAX,
            directory_root: id.clone(),
            behind_record_count: u64::MAX,
        };
        let mut directory = crate::ResourceArchiveIndexDirectoryV1 {
            id: id.clone(),
            previous_root: Some(id.clone()),
            membership_pages: vec![id.clone()],
            temporal_pages: vec![id.clone()],
            blob_ids: vec![id.clone()],
            archived_record_count: u64::MAX,
            lookup_root: id.clone(),
            semantic_digest: id.clone(),
            horizon: Some(ResourceArchiveDirectoryHorizonV1 {
                line: Some(ResourceArchiveLineV1 {
                    point: point.clone(),
                    before: SimTime::from_minutes(i64::MIN),
                }),
                cut: Some(point),
                filter_root: Some(id.clone()),
                filter_count: u64::MAX,
                staged_filter_root: Some(id.clone()),
            }),
            carried: None,
        };
        let largest = encoded_len(&directory)?;
        directory.carried = Some(ResourceArchiveCarriedV1 {
            record_count: u64::MAX,
            blobs: Vec::new(),
        });
        let directory_carried = encoded_len(&directory)? - largest;
        let directory_id = encoded_len(&id)?;
        let widest = ResourceArchiveLookupEntryV1 {
            key_digest: id.clone(),
            blob_id: id.clone(),
            ordinal: u16::MAX,
            r: Some(u64::MAX),
        };
        let lookup_leaf_bound = encoded_len(&crate::ResourceArchiveLookupPageV1 {
            prefix: "0".repeat(crate::MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH),
            entries: vec![widest; crate::MAX_RESOURCE_ARCHIVE_LOOKUP_LEAF_ENTRIES],
            children: BTreeMap::new(),
        })?;
        Ok(Self {
            lookup_leaf_bound,
            directory: largest,
            directory_carried,
            directory_id,
            blob: encoded_len(&crate::ResourceArchiveBlobV1 {
                format_version: 1,
                expected_source_root: id.clone(),
                records: Vec::new(),
                content_id: id.clone(),
            })?,
            membership_page: encoded_len(&crate::ResourceArchiveMembershipPageV1 {
                id: id.clone(),
                memberships: Vec::new(),
                semantic_digest: id.clone(),
            })?,
            temporal_page: encoded_len(&crate::ResourceArchiveTemporalPageV1 {
                id: id.clone(),
                entries: Vec::new(),
                semantic_digest: id,
            })?,
            lookup_leaf: encoded_len(&crate::ResourceArchiveLookupPageV1 {
                prefix: String::new(),
                entries: vec![entry.clone()],
                children: BTreeMap::new(),
            })? - encoded_len(&entry)?,
            lookup_interior: encoded_len(&crate::ResourceArchiveLookupPageV1 {
                prefix: String::new(),
                entries: Vec::new(),
                children: child,
            })? - lookup_child,
            lookup_child,
        })
    }

    /// The encoded bytes of the canonical lookup pages over `entries`, the
    /// complete key set under a prefix of `depth` nibbles, ordered by key
    /// digest, each with its encoded size and whether the step adds it: one
    /// leaf while they fit, otherwise an interior page over one subtree per
    /// next nibble, as the lookup extension builds them. Returns the bytes
    /// written and the bytes the read-back loads: the pages on the paths of
    /// the added entries (a split leaf's new pages that hold no added entry
    /// are written, never read back).
    fn lookup_subtree(&self, depth: usize, entries: &[(&str, u64, bool)]) -> (u64, u64) {
        let depth_bytes = depth as u64;
        let added = entries.iter().any(|(_, _, added)| *added);
        if entries.len() <= crate::MAX_RESOURCE_ARCHIVE_LOOKUP_LEAF_ENTRIES
            || depth >= crate::MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH
        {
            let sum: u64 = entries.iter().map(|(_, bytes, _)| bytes).sum();
            let bytes =
                self.lookup_leaf + depth_bytes + sum + (entries.len() as u64).saturating_sub(1);
            return (bytes, if added { bytes } else { 0 });
        }
        let mut written = 0;
        let mut back = 0;
        let mut children = 0_u64;
        for group in entries.chunk_by(|(left, _, _), (right, _, _)| {
            left.as_bytes()[depth] == right.as_bytes()[depth]
        }) {
            children += 1;
            let (group_written, group_back) = self.lookup_subtree(depth + 1, group);
            written += group_written;
            back += group_back;
        }
        let page = self.lookup_interior + depth_bytes + children * self.lookup_child + children - 1;
        (written + page, if added { back + page } else { 0 })
    }
}

/// The rewrite of the lookup index a horizon step's added keys cost, as
/// the planner charges it (G-140 hardening H2, CM Design's (b): a charge
/// computed from the index the prepare reads, page by page). A key's path
/// is read before it is charged, so pricing it reads nothing. Every page on
/// the path is rewritten once a step: an interior page at its stored size
/// (a child id keeps its length), and one more child where the key opens a
/// nibble the page has none for; the leaf, or the new subtree under the
/// missing child, at the encoded size of the canonical pages over its
/// stored entries and the step's added ones, a split included. The
/// enqueue's read-back reads the pages on the added keys' paths, which is
/// all of them but the new pages of a split leaf that hold no added key. A
/// prune in the same step changes the pages it is computed from: the
/// planner does not size that.
struct IndexCharge {
    /// The head directory's lookup root; `None` before the first commit.
    root: Option<String>,
    /// The interior pages on the step's paths, by prefix: stored size and
    /// the nibbles of the children the step adds.
    interiors: BTreeMap<String, (u64, BTreeSet<u8>)>,
    /// The leaves the step rewrites and the subtrees it adds, by prefix:
    /// every entry the rewritten pages hold, by key digest, with its
    /// encoded size and whether the step adds it.
    leaves: BTreeMap<String, BTreeMap<String, (u64, bool)>>,
    /// The read-back charged so far.
    charged_back: u64,
}

/// One key's price against an [`IndexCharge`], applied when the key is
/// taken.
#[derive(Clone)]
struct IndexPrice {
    /// The change of the bytes written and read back. Either can be
    /// negative: a key that splits a leaf already holding an added key
    /// leaves the split pages without one out of the read-back (G-140
    /// hardening fix round 1, S1).
    written: i64,
    back: i64,
    /// Interior pages the key's path first touches, with their stored size.
    interiors: Vec<(String, u64)>,
    /// The child the key adds to an interior page.
    child: Option<(String, u8)>,
    /// The leaf or new subtree the key lands in, and its entries after it.
    leaf: String,
    entries: BTreeMap<String, (u64, bool)>,
}

impl IndexCharge {
    fn subtree(
        frames: &Frames,
        depth: usize,
        entries: &BTreeMap<String, (u64, bool)>,
    ) -> (u64, u64) {
        let entries: Vec<(&str, u64, bool)> = entries
            .iter()
            .map(|(digest, (bytes, added))| (digest.as_str(), *bytes, *added))
            .collect();
        frames.lookup_subtree(depth, &entries)
    }

    /// What adding `key_digest`, with an entry of `entry_bytes`, costs. The
    /// key's path must have been read through `reader`.
    fn price(
        &self,
        reader: &StepReader<'_>,
        frames: &Frames,
        key_digest: &str,
        entry_bytes: u64,
    ) -> Result<IndexPrice, ResourceError> {
        let mut bytes = 0_u64;
        let mut interiors = Vec::new();
        let mut child = None;
        let mut stored = None;
        let mut leaf = String::new();
        if let Some(root) = &self.root {
            let mut page_id = root.clone();
            let mut depth = 0;
            loop {
                let prefix = &key_digest[..depth];
                let page = reader.page(&page_id, prefix)?;
                if page.children.is_empty() {
                    leaf = prefix.to_owned();
                    if !self.leaves.contains_key(prefix) {
                        let mut entries = BTreeMap::new();
                        for entry in &page.entries {
                            entries.insert(entry.key_digest.clone(), (encoded_len(entry)?, false));
                        }
                        stored = Some(entries);
                    }
                    break;
                }
                if !self.interiors.contains_key(prefix) {
                    let size =
                        reader.loaded_size(crate::RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, &page_id);
                    interiors.push((prefix.to_owned(), size));
                    bytes += size;
                }
                let nibble = &key_digest[depth..=depth];
                if let Some(next) = page.children.get(nibble) {
                    page_id.clone_from(next);
                    depth += 1;
                    if depth > crate::MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH {
                        return Err(invalid_input("a lookup path passes its depth bound"));
                    }
                    continue;
                }
                let nibble = nibble.as_bytes()[0];
                if !self
                    .interiors
                    .get(prefix)
                    .is_some_and(|(_, added)| added.contains(&nibble))
                {
                    bytes += frames.lookup_child + 1;
                    child = Some((prefix.to_owned(), nibble));
                }
                leaf = key_digest[..=depth].to_owned();
                break;
            }
        }
        let (before, mut entries) = match self.leaves.get(&leaf) {
            Some(entries) => (Self::subtree(frames, leaf.len(), entries), entries.clone()),
            None => ((0, 0), stored.unwrap_or_default()),
        };
        entries.insert(key_digest.to_owned(), (entry_bytes, true));
        let after = Self::subtree(frames, leaf.len(), &entries);
        let signed = |bytes: u64| i64::try_from(bytes).map_err(|_| ResourceError::Overflow);
        // The interior pages and the child are on the key's own path: read
        // back as written.
        Ok(IndexPrice {
            written: signed(bytes + after.0)? - signed(before.0)?,
            back: signed(bytes + after.1)? - signed(before.1)?,
            interiors,
            child,
            leaf,
            entries,
        })
    }

    fn apply(&mut self, price: IndexPrice) -> Result<(), ResourceError> {
        self.apply_logged(price, None)
    }

    /// [`Self::apply`], recording in `undo` what it replaces.
    fn apply_logged(
        &mut self,
        price: IndexPrice,
        mut undo: Option<&mut IndexUndo>,
    ) -> Result<(), ResourceError> {
        if let Some(undo) = undo.as_deref_mut() {
            undo.charged_back.get_or_insert(self.charged_back);
        }
        for (prefix, size) in price.interiors {
            let old = self
                .interiors
                .insert(prefix.clone(), (size, BTreeSet::new()));
            if let Some(undo) = undo.as_deref_mut() {
                undo.interiors.push((prefix, old));
            }
        }
        if let Some((prefix, nibble)) = price.child {
            if let Some(undo) = undo.as_deref_mut() {
                undo.interiors
                    .push((prefix.clone(), self.interiors.get(&prefix).cloned()));
            }
            self.interiors.entry(prefix).or_default().1.insert(nibble);
        }
        let old = self.leaves.insert(price.leaf.clone(), price.entries);
        if let Some(undo) = undo {
            undo.leaves.push((price.leaf, old));
        }
        self.charged_back = add_signed(self.charged_back, price.back)?;
        Ok(())
    }

    /// Restores what the prices applied with `undo` replaced.
    fn rollback(&mut self, undo: IndexUndo) {
        for (prefix, old) in undo.leaves.into_iter().rev() {
            match old {
                Some(entries) => self.leaves.insert(prefix, entries),
                None => self.leaves.remove(&prefix),
            };
        }
        for (prefix, old) in undo.interiors.into_iter().rev() {
            match old {
                Some(interior) => self.interiors.insert(prefix, interior),
                None => self.interiors.remove(&prefix),
            };
        }
        if let Some(charged_back) = undo.charged_back {
            self.charged_back = charged_back;
        }
    }
}

/// What prices applied to an [`IndexCharge`] replaced, so that a carry unit
/// can be priced whole before the step decides to take it.
#[derive(Default)]
struct IndexUndo {
    interiors: Vec<(String, Option<IndexInterior>)>,
    leaves: Vec<(String, Option<IndexLeafGroup>)>,
    charged_back: Option<u64>,
}

/// An interior page an [`IndexCharge`] charged: its stored size and the
/// nibbles of the children the step adds.
type IndexInterior = (u64, BTreeSet<u8>);

/// A leaf group an [`IndexCharge`] charged: its entries by key digest, each
/// with its encoded size and whether the step adds it.
type IndexLeafGroup = BTreeMap<String, (u64, bool)>;

/// What the objects of a horizon step are charged as its units are taken
/// (G-140 hardening H1 and H2): the blobs, membership and temporal pages
/// of its selected and carried records, the directory, and the lookup
/// rewrite of their keys. The enqueue reads every part back but a split
/// leaf's pages that hold no added key.
struct ObjectCharge {
    frames: Frames,
    index: IndexCharge,
    /// The revision the commit's lookup entries carry.
    revision: Option<u64>,
    /// Records taken so far, which place the next one in its blob.
    selected: usize,
    carried: usize,
    /// The sequence of the previous receipt, the step's first selected
    /// record, and its place among the selection once it is known.
    receipt_sequence: u64,
    /// The directory's reservation charged so far: an upper bound of the
    /// directory the step writes, which the assembled step's own size
    /// replaces.
    directory: u64,
}

impl ObjectCharge {
    fn new(
        state: &ResourceState,
        reader: &StepReader<'_>,
        receipt_sequence: u64,
    ) -> Result<Self, ResourceError> {
        let root = match &state.archive_head.directory_root {
            Some(head) => Some(reader.directory(head)?.lookup_root.clone()),
            None => None,
        };
        Ok(Self {
            frames: Frames::new()?,
            index: IndexCharge {
                root,
                interiors: BTreeMap::new(),
                leaves: BTreeMap::new(),
                charged_back: 0,
            },
            revision: Some(
                state
                    .archive_head
                    .revision
                    .checked_add(1)
                    .ok_or(ResourceError::Overflow)?,
            ),
            selected: 0,
            carried: 0,
            receipt_sequence,
            directory: 0,
        })
    }

    /// The bytes one more element of a list of `taken` costs in a page of
    /// `frame` bytes: the page's framing when the element opens a new page,
    /// else a comma.
    fn element(taken: usize, frame: u64, bytes: u64) -> u64 {
        if taken.is_multiple_of(crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES) {
            frame + bytes
        } else {
            bytes + 1
        }
    }

    fn entry_bytes(&self, key_digest: &str, taken: usize) -> Result<u64, ResourceError> {
        encoded_len(&ResourceArchiveLookupEntryV1 {
            key_digest: key_digest.to_owned(),
            blob_id: placeholder_id(),
            ordinal: u16::try_from(taken % crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES)
                .map_err(|_| ResourceError::Overflow)?,
            r: self.revision,
        })
    }

    /// The place of a selected record in the step's selection, which the
    /// commit orders by terminal sequence. The planner takes the previous
    /// receipt first and the rest in sequence order, so the place of each
    /// later record is known when it is taken. The receipt's is known only
    /// once the selection is done ([`Self::receipt_place`]): until then it
    /// is charged at the widest place, so that its correction only lowers
    /// the charge.
    fn selected_place(&self, sequence: u64) -> usize {
        if self.selected == 0 {
            return RECEIPT_PLACE;
        }
        self.selected - 1 + usize::from(self.receipt_sequence < sequence)
    }

    /// The receipt's place once the selection is done: one past every
    /// other selected record with a smaller sequence.
    fn receipt_place(&self, selected: &[(u64, ResourceTerminalRecordKeyV1)]) -> usize {
        selected
            .iter()
            .filter(|(sequence, _)| *sequence < self.receipt_sequence)
            .count()
    }

    /// The directory's share of one more selected record: three ids when
    /// it opens a blob beyond the first.
    fn selected_directory(&self) -> u64 {
        if self.selected == 0 {
            self.frames.directory
        } else if self
            .selected
            .is_multiple_of(crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES)
        {
            3 * (self.frames.directory_id + 1)
        } else {
            0
        }
    }

    /// The directory's share of the carried record taken `taken`-th: its
    /// carried list on the first, an id when it opens a blob.
    fn carried_directory(&self, taken: usize) -> u64 {
        if taken == 0 {
            self.frames.directory_carried + self.frames.directory_id
        } else if taken.is_multiple_of(crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES) {
            self.frames.directory_id + 1
        } else {
            0
        }
    }

    /// A selected record's blob, membership and temporal bytes, at its
    /// place in the step's selection, and its share of the directory.
    fn selected_record(
        &self,
        record: &ResourceTerminalArchiveRecordV1,
    ) -> Result<u64, ResourceError> {
        let ordinal = u16::try_from(
            self.selected_place(record.terminal_sequence)
                % crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES,
        )
        .map_err(|_| ResourceError::Overflow)?;
        let membership = encoded_len(&crate::ResourceArchiveMembershipV1 {
            key: record.key.clone(),
            blob_id: placeholder_id(),
            ordinal,
            terminal_sequence: record.terminal_sequence,
            semantic_digest: record.semantic_digest.clone(),
        })?;
        let temporal = encoded_len(&crate::ResourceArchiveTemporalEntryV1 {
            terminal_sequence: record.terminal_sequence,
            key: record.key.clone(),
        })?;
        Ok(
            Self::element(self.selected, self.frames.blob, record_bytes(record)?)
                + Self::element(self.selected, self.frames.membership_page, membership)
                + Self::element(self.selected, self.frames.temporal_page, temporal)
                + self.selected_directory(),
        )
    }

    /// A selected key's lookup rewrite; its path must have been read.
    fn selected_lookup(
        &self,
        reader: &StepReader<'_>,
        key_digest: &str,
        sequence: u64,
    ) -> Result<IndexPrice, ResourceError> {
        let entry = self.entry_bytes(key_digest, self.selected_place(sequence))?;
        self.index.price(reader, &self.frames, key_digest, entry)
    }

    fn take_selected(&mut self, price: IndexPrice) -> Result<(), ResourceError> {
        self.directory += self.selected_directory();
        self.selected += 1;
        self.index.apply(price)
    }

    /// A carried record's bytes in its carried blob, its share of the
    /// directory and its key's lookup rewrite, written and read back, as the
    /// carried record taken `offset` places after those taken so far; the
    /// key's path must have been read, and the prices of the records before
    /// it applied.
    fn carried_record(
        &self,
        reader: &StepReader<'_>,
        record: &ResourceTerminalArchiveRecordV1,
        key_digest: &str,
        offset: usize,
    ) -> Result<CarriedUnit, ResourceError> {
        let taken = self.carried + offset;
        let blob = signed(
            Self::element(taken, self.frames.blob, record_bytes(record)?)
                + self.carried_directory(taken),
        )?;
        let entry = self.entry_bytes(key_digest, taken)?;
        let price = self.index.price(reader, &self.frames, key_digest, entry)?;
        Ok(CarriedUnit {
            write: blob + price.written,
            back: blob + price.back,
            price,
        })
    }

    fn take_carried(&mut self, price: IndexPrice) -> Result<(), ResourceError> {
        self.directory += self.carried_directory(self.carried);
        self.carried += 1;
        self.index.apply(price)
    }

    /// A unit's charge, written and read back: `bytes` of its own and its
    /// key's lookup `price`, which may be negative (fix round 1, S1).
    fn unit(bytes: u64, price: &IndexPrice) -> Result<(i64, i64), ResourceError> {
        let bytes = signed(bytes)?;
        Ok((bytes + price.written, bytes + price.back))
    }

    /// What placing the receipt at `place` instead of [`RECEIPT_PLACE`]
    /// changes: the width of its ordinal, once in its membership and once
    /// in its lookup entry, both read back. Never more than 0.
    fn receipt_moved(place: usize) -> Result<i64, ResourceError> {
        let width = |place: usize| -> Result<i64, ResourceError> {
            i64::try_from(encoded_len(
                &(place % crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES),
            )?)
            .map_err(|_| ResourceError::Overflow)
        };
        width(place).and_then(|moved| width(RECEIPT_PLACE).map(|charged| moved - charged))
    }

    /// What a prune in the step can add to the lookup read-back the step
    /// charged for `keys` added keys: a fold (a delete that leaves a
    /// subtree few enough entries for one leaf) puts one leaf on an added
    /// key's path in place of pages charged already, and a delete only
    /// shrinks the other pages on it. So each added key's path reads back
    /// at most one leaf more than charged, which this reserves; the step's
    /// exact lookup read-back replaces the charge and the reserve once it
    /// is assembled, which only lowers the charge.
    fn fold_reserve(&self, keys: usize) -> u64 {
        self.frames.lookup_leaf_bound * keys as u64
    }

    /// Keys the step adds to the index so far.
    fn added(&self) -> usize {
        self.selected + self.carried
    }
}

/// The place the previous receipt is charged at until the step's selection
/// is done: one with the widest ordinal.
const RECEIPT_PLACE: usize = crate::MAX_RESOURCE_ARCHIVE_PAGE_ENTRIES - 1;

/// One carried record's charge, priced before the step takes it.
struct CarriedUnit {
    write: i64,
    back: i64,
    price: IndexPrice,
}

fn signed(bytes: u64) -> Result<i64, ResourceError> {
    i64::try_from(bytes).map_err(|_| ResourceError::Overflow)
}

fn add_signed(bytes: u64, delta: i64) -> Result<u64, ResourceError> {
    bytes
        .checked_add_signed(delta)
        .ok_or(ResourceError::Overflow)
}

/// Test-only record of the selected keys the planner took on this thread
/// (fix round 1, S1; CM Design's condition, 2026-12-18): how many had a
/// negative lookup read-back share, the lowest share, how many whole units
/// read back less than nothing, and the smallest unit's own bytes (its
/// record, membership and temporal elements and directory share).
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectedProbe {
    pub(crate) negative_lookup_shares: u64,
    pub(crate) lowest_lookup_share: i64,
    pub(crate) negative_units: u64,
    pub(crate) smallest_unit: Option<u64>,
}

#[cfg(test)]
impl SelectedProbe {
    pub(crate) const EMPTY: Self = Self {
        negative_lookup_shares: 0,
        lowest_lookup_share: 0,
        negative_units: 0,
        smallest_unit: None,
    };
}

#[cfg(test)]
thread_local! {
    pub(crate) static SELECTED_PROBE: Cell<SelectedProbe> = const { Cell::new(SelectedProbe::EMPTY) };
}

/// Notes a selected key taken: its unit's own `bytes`, its lookup
/// read-back `share` and the unit's whole read-back `back`.
#[cfg(test)]
fn note_selected(bytes: u64, share: i64, back: i64) {
    SELECTED_PROBE.with(|probe| {
        let mut seen = probe.get();
        if share < 0 {
            seen.negative_lookup_shares += 1;
        }
        seen.lowest_lookup_share = seen.lowest_lookup_share.min(share);
        if back < 0 {
            seen.negative_units += 1;
        }
        seen.smallest_unit = Some(
            seen.smallest_unit
                .map_or(bytes, |smallest| smallest.min(bytes)),
        );
        probe.set(seen);
    });
}

/// The bytes the enqueue reads back of a step's lookup pages: the pages
/// on the paths of the keys the step archives or carries, from the new
/// root (`verify_resource_archive_lookup_entries`). Every such page is one
/// the step writes, so the walk reads only `prepared`'s own pages and adds
/// no I/O (CM Design, 2026-12-18); a page it does not hold fails loudly.
fn lookup_read_back(prepared: &PreparedResourceArchiveBatchV1) -> Result<u64, ResourceError> {
    let mut keys = prepared
        .selected
        .iter()
        .chain(&prepared.carried)
        .map(crate::resource_archive_lookup_key_digest)
        .collect::<Result<Vec<_>, _>>()?;
    keys.sort();
    lookup_pages_read_back(
        &prepared.lookup_pages,
        &prepared.directory.lookup_root,
        &keys,
    )
}

/// The encoded bytes of the pages of `pages` on the paths of `keys`
/// (sorted key digests) from `root`, each page once.
fn lookup_pages_read_back(
    pages: &BTreeMap<String, crate::ResourceArchiveLookupPageV1>,
    root: &str,
    keys: &[String],
) -> Result<u64, ResourceError> {
    fn walk(
        pages: &BTreeMap<String, crate::ResourceArchiveLookupPageV1>,
        id: &str,
        depth: usize,
        keys: &[String],
    ) -> Result<u64, ResourceError> {
        let page = pages
            .get(id)
            .ok_or_else(|| invalid_input("a read-back page is not new"))?;
        let mut total = encoded_len(page)?;
        if page.children.is_empty() {
            return Ok(total);
        }
        for group in keys.chunk_by(|left, right| left.as_bytes()[depth] == right.as_bytes()[depth])
        {
            if let Some(child) = page.children.get(&group[0][depth..=depth]) {
                total += walk(pages, child, depth + 1, group)?;
            }
        }
        Ok(total)
    }
    walk(pages, root, 0, keys)
}

/// A step's budget as it is spent.
struct Spend {
    budget: ResourceArchiveStepBudgetV1,
    read: u64,
    write: u64,
    /// The read-back charged (G-140 hardening H1): counted against the read
    /// limit with [`Self::read`].
    back: u64,
    /// Whether the step prunes a key: then each added key's read-back
    /// holds a fold reserve ([`ObjectCharge::fold_reserve`]).
    prunes: bool,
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
    /// Whether a unit that reads `read` bytes, writes `write` and has
    /// `back` bytes read back fits what is left: the read limit bounds the
    /// reads and the read-back together (G-140 hardening H1). A unit's
    /// write and read-back are signed: a key can shrink the lookup pages
    /// the step reads back (fix round 1, S1); the step's totals never fall
    /// below 0, since each is the exact size of what the units taken add.
    fn fits(&self, read: u64, write: i64, back: i64) -> bool {
        self.budget.max_read_bytes.is_none_or(|limit| {
            i128::from(self.read) + i128::from(read) + i128::from(self.back) + i128::from(back)
                <= i128::from(limit)
        }) && self.fits_write(write)
    }

    /// Whether `write` more bytes fit the write limit, whatever was read.
    fn fits_write(&self, write: i64) -> bool {
        self.budget
            .max_write_bytes
            .is_none_or(|limit| i128::from(self.write) + i128::from(write) <= i128::from(limit))
    }

    fn take(&mut self, read: u64, write: i64, back: i64) -> Result<(), ResourceError> {
        if !self.fits(read, write, back) {
            self.forced = true;
        }
        self.read += read;
        self.write = add_signed(self.write, write)?;
        self.back = add_signed(self.back, back)?;
        Ok(())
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
    /// The budget is a target. The step always takes its first unit (the
    /// opening's line search and its pins' lookups, the first carry blob,
    /// the first leaving record or leaf of the build and prune), even when
    /// it does not fit. The read charge includes all reads made to select
    /// units and the enqueue read-back. If a unit does not fit and is
    /// declined, selection stops and the excess charge is at most that
    /// unit's sizing reads (see [`ResourceArchiveStepBudgetV1::max_read_bytes`]).
    /// After selection, pruning may read unchanged sibling pages to check
    /// whether pages can collapse. Those reads are outside the charge, and
    /// the enqueue check may repeat them. Each unit's writes are charged at
    /// the encoded size of the objects it adds, the lookup rewrite computed
    /// from the index pages the prepare read; pruned leaves are estimates
    /// (G-140 hardening H1 and H2; see
    /// [`ResourceArchiveStepBudgetV1::max_write_bytes`]).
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
            back: 0,
            prunes: false,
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
        spend.take(reader.loaded_bytes(), 0, 0)?;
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
        // with it. Each unit is charged what it adds to the commit, written
        // and read back (G-140 hardening H1 and H2): the receipt its record
        // in the step's first blob and pages, its lookup rewrite and the
        // directory, reserved at the largest the step can write and charged
        // at its own size once the step is assembled.
        let path = lookup_path_read(&reader, &receipt_digest)?;
        let mut charge = ObjectCharge::new(self, &reader, previous_receipt)?;
        let price = charge.selected_lookup(&reader, &receipt_digest, previous_receipt)?;
        let (write, back) = ObjectCharge::unit(
            charge
                .selected_record(&self.terminal_archive_record(&receipt_key, previous_receipt)?)?,
            &price,
        )?;
        spend.take(path, write, back)?;
        charge.take_selected(price)?;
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
                spend.take(reader.loaded_bytes() - looked_up, 0, 0)?;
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
                if !forced && !spend.fits(reader.loaded_bytes() - before, 0, 0) {
                    spend.decline(
                        reader.loaded_bytes() - before,
                        ResourceArchiveDeclinedUnitV1::CarryBlob,
                    );
                    break;
                }
                for (_, entry) in &range[index..unit_end] {
                    reader.entry(&entry.key_digest)?;
                    if !forced && !spend.fits(reader.loaded_bytes() - before, 0, 0) {
                        spend.decline(
                            reader.loaded_bytes() - before,
                            ResourceArchiveDeclinedUnitV1::CarryBlob,
                        );
                        break 'blobs;
                    }
                }
                // Each key's record in a carried blob and its lookup
                // rewrite, written and read back (G-140 hardening H1 and
                // H2), priced in the order the keys are taken. The unit's
                // read-back is part of the unit, as its reads are: the
                // unit is turned down unless the most its read-back reaches
                // over its keys fits with its reads, so the read limit
                // never ends the chunk inside a blob (S26).
                let mut undo = IndexUndo::default();
                let mut units = Vec::with_capacity(unit_end - index);
                let (mut back, mut peak) = (0_i64, 0_i64);
                for (offset, (_, entry)) in range[index..unit_end].iter().enumerate() {
                    let record = blob
                        .records
                        .get(usize::from(entry.ordinal))
                        .cloned()
                        .ok_or_else(|| {
                            invalid_input("a pinned entry's ordinal is outside its blob")
                        })?;
                    let unit =
                        charge.carried_record(&reader, &record, &entry.key_digest, offset)?;
                    back += unit.back;
                    peak = peak.max(back);
                    charge
                        .index
                        .apply_logged(unit.price.clone(), Some(&mut undo))?;
                    units.push((record.key.clone(), unit));
                }
                charge.index.rollback(undo);
                let read = reader.loaded_bytes() - before;
                if !forced && !spend.fits(read, 0, peak) {
                    spend.decline(read, ResourceArchiveDeclinedUnitV1::CarryBlob);
                    break;
                }
                spend.take(read, 0, 0)?;
                for (key, unit) in units {
                    // The blob, its paths and their read-back are charged
                    // with the unit: only the write limit can end the chunk
                    // inside it, so a unit over the read limit is carried
                    // whole (S26).
                    if !(carried.is_empty() || spend.fits_write(unit.write)) {
                        break 'blobs;
                    }
                    spend.take(0, unit.write, unit.back)?;
                    charge.take_carried(unit.price)?;
                    carried.push(key);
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
                // The filter pages it changes are read back as written.
                let write = signed(write)?;
                if progressed && !spend.fits(read, write, write) {
                    stopped = true;
                    spend.decline(read, ResourceArchiveDeclinedUnitV1::LeavingRecord);
                    return Ok(false);
                }
                progressed = true;
                spend.take(read, write, write)?;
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
                if progressed && !spend.fits(trailing, 0, 0) {
                    stopped = true;
                    spend.decline(trailing, ResourceArchiveDeclinedUnitV1::LeavingRecord);
                } else {
                    spend.take(trailing, 0, 0)?;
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
            // The fold reserve of the keys added so far, taken with the
            // first leaf the step prunes.
            let reserve = charge.fold_reserve(charge.added());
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
                    // A pruned leaf is not read back; the first one the step
                    // prunes takes the fold reserve.
                    let write = signed(write)?;
                    let back = if stale > 0 && !spend.prunes {
                        signed(reserve)?
                    } else {
                        0
                    };
                    if ((progressed || !forced) && !spend.fits(read, write, back))
                        || pruned + stale > MAX_RESOURCE_ARCHIVE_PRUNE_KEYS
                    {
                        spend.decline(read, ResourceArchiveDeclinedUnitV1::PruneLeaf);
                        return Ok(false);
                    }
                    progressed = true;
                    spend.take(read, write, back)?;
                    spend.prunes |= stale > 0;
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
            // Its record in the step's blob and pages, written and read
            // back (G-140 hardening H1 and H2).
            let record = charge.selected_record(&self.terminal_archive_record(key, *sequence)?)?;
            if !spend.fits(0, signed(record)?, signed(record)?) {
                break;
            }
            // Its lookup path, read exactly to size it (CM Design ruling,
            // G-140 run 4 point 2), and its rewrite; a path that does not
            // fit is the step's one unit turned down (point 3).
            let digest = crate::resource_archive_lookup_key_digest(key)?;
            let read = lookup_path_read(&reader, &digest)?;
            let price = charge.selected_lookup(&reader, &digest, *sequence)?;
            let (write, mut back) = ObjectCharge::unit(record, &price)?;
            if spend.prunes {
                back += signed(charge.fold_reserve(1))?;
            }
            if !spend.fits(read, write, back) {
                spend.decline(read, ResourceArchiveDeclinedUnitV1::SelectedKey);
                break;
            }
            spend.take(read, write, back)?;
            #[cfg(test)]
            note_selected(record, price.back, back);
            charge.take_selected(price)?;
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
        // The receipt at its place in the selection, now that it is done
        // (G-140 hardening H1 and H2).
        let moved = ObjectCharge::receipt_moved(charge.receipt_place(&plan.selected))?;
        spend.write = add_signed(spend.write, 2 * moved)?;
        spend.back = add_signed(spend.back, 2 * moved)?;
        charge.index.charged_back = add_signed(charge.index.charged_back, moved)?;
        let prepared = self.assemble_horizon_step(&reader, &plan)?;
        // The directory at its own size, for the bound reserved above; it
        // is written and read back.
        let directory = encoded_len(&prepared.directory)?;
        spend.write = (spend.write + directory).saturating_sub(charge.directory);
        spend.back = (spend.back + directory).saturating_sub(charge.directory);
        // A prune edits the index before the step's keys are added, so
        // the pages their paths read back are known only now: on a step
        // that prunes, the lookup read-back is its exact size.
        if prepared
            .horizon
            .as_ref()
            .is_some_and(|horizon| !horizon.pruned.is_empty())
        {
            // Every key added before the first pruned leaf took its reserve
            // with that leaf, every later one with itself.
            let reserved = if spend.prunes {
                charge.fold_reserve(charge.added())
            } else {
                0
            };
            let charged = charge.index.charged_back + reserved;
            let exact = lookup_read_back(&prepared)?;
            // The reserve covers what a prune adds to the added keys' paths
            // (fix round 1, N3): the exact size only lowers the charge.
            debug_assert!(
                exact <= charged,
                "a prune step's lookup read-back {exact} passes its charge and reserve {charged}"
            );
            spend.back = (spend.back + exact).saturating_sub(charged);
        }
        let estimate = ResourceArchiveStepEstimateV1 {
            read_bytes: spend.read,
            write_bytes: spend.write,
            read_back_bytes: spend.back,
            forced: spend.forced,
            declined_read_bytes: spend.declined.map_or(0, |(bytes, _)| bytes),
            declined_unit: spend.declined.map(|(_, unit)| unit),
        };
        Ok(Some((prepared, estimate)))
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

#[cfg(test)]
mod tests {
    //! The step planner's charges against the lookup extension itself
    //! (G-140 hardening fix round 1, S1 and N3).

    use super::*;
    use crate::{
        LookupEdit, RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE, ResourceArchiveRetentionHandleV1,
        ResourceArchiveRetentionPhaseV1, ResourceArchiveStepBudgetV1,
    };

    /// An in-memory store of lookup pages.
    #[derive(Default)]
    struct Pages(RefCell<BTreeMap<(String, String), Vec<u8>>>);

    impl ResourceArchiveStore for Pages {
        fn store_resource_archive_object(
            &self,
            namespace: &str,
            object_id: &str,
            bytes: &[u8],
        ) -> Result<(), ResourceError> {
            self.0
                .borrow_mut()
                .insert((namespace.to_owned(), object_id.to_owned()), bytes.to_vec());
            Ok(())
        }

        fn load_resource_archive_object(
            &self,
            namespace: &str,
            object_id: &str,
        ) -> Result<Option<Vec<u8>>, ResourceError> {
            Ok(self
                .0
                .borrow()
                .get(&(namespace.to_owned(), object_id.to_owned()))
                .cloned())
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

    /// A key digest: `prefix`, then `n` in hexadecimal, 64 characters.
    fn key(prefix: &str, n: u64) -> String {
        format!("{prefix}{n:0width$x}", width = 64 - prefix.len())
    }

    fn entry(key: &str, blob: u64, ordinal: u16, r: u64) -> ResourceArchiveLookupEntryV1 {
        ResourceArchiveLookupEntryV1 {
            key_digest: key.to_owned(),
            blob_id: format!("{blob:064x}"),
            ordinal,
            r: Some(r),
        }
    }

    /// Builds the canonical index over `entries` in `store`: its root.
    fn index(store: &Pages, entries: Vec<ResourceArchiveLookupEntryV1>) -> String {
        let mut edit = LookupEdit::new(store, None);
        edit.insert(entries).expect("insert");
        let lookup = edit.finish().expect("finish");
        for (id, page) in &lookup.pages {
            store
                .store_resource_archive_object(
                    RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
                    id,
                    &serde_json::to_vec(page).expect("encode"),
                )
                .expect("store");
        }
        lookup.root
    }

    fn charge(root: &str) -> IndexCharge {
        IndexCharge {
            root: Some(root.to_owned()),
            interiors: BTreeMap::new(),
            leaves: BTreeMap::new(),
            charged_back: 0,
        }
    }

    fn spend(max_bytes: Option<u64>) -> Spend {
        Spend {
            budget: ResourceArchiveStepBudgetV1 {
                max_records: 1_024,
                max_read_bytes: max_bytes,
                max_write_bytes: max_bytes,
            },
            read: 0,
            write: 0,
            back: 0,
            prunes: false,
            forced: false,
            declined: None,
        }
    }

    /// Fix round 1, S1. A leaf holds 8 stored keys, 7 under nibble `0` and
    /// A under `5`. A step carries A (its entry rewritten in place, so the
    /// whole leaf is read back), then selects B under `5`: the leaf splits,
    /// and the 7 keys' page leaves the read-back, so B's lookup read-back is
    /// negative, by more than a small record's own bytes. The planner takes
    /// both units, with and without byte limits, and its charges are those
    /// of the lookup extension's own edit: written, every new page; read
    /// back, the pages on A's and B's paths. A charge that sums a unit's
    /// share as unsigned fails B with `Overflow`; one that clamps it at 0
    /// over-charges the read-back.
    #[test]
    fn a_key_that_splits_a_leaf_of_an_added_key_charges_a_negative_read_back() {
        let store = Pages::default();
        let a = key("5", 1);
        let b = key("5", 2);
        let mut stored: Vec<_> = (1..=7_u16)
            .map(|n| entry(&key("0", u64::from(n)), 1, n, 1))
            .collect();
        stored.push(entry(&a, 1, 0, 1));
        let root = index(&store, stored);
        let frames = Frames::new().expect("frames");
        let reader = StepReader::at_head(None, &store);
        let mut index_charge = charge(&root);
        let a_new = entry(&a, 2, 0, 2);
        let b_new = entry(&b, 3, 0, 2);
        let price_a = index_charge
            .price(&reader, &frames, &a, encoded_len(&a_new).expect("a"))
            .expect("price A");
        index_charge.apply(price_a.clone()).expect("apply A");
        let price_b = index_charge
            .price(&reader, &frames, &b, encoded_len(&b_new).expect("b"))
            .expect("price B");
        // A selected record of under 450 bytes, its blob, membership and
        // temporal elements included.
        let small = 400_u64;
        assert!(
            small.checked_add_signed(price_b.back).is_none(),
            "B's read-back {} would not go negative for a {small}-byte record",
            price_b.back
        );
        index_charge.apply(price_b.clone()).expect("apply B");

        let mut edit = LookupEdit::new(&store, Some(&root));
        edit.insert(vec![a_new, b_new]).expect("insert");
        let lookup = edit.finish().expect("finish");
        let mut keys = vec![a.clone(), b.clone()];
        keys.sort();
        let read_back = lookup_pages_read_back(&lookup.pages, &lookup.root, &keys).expect("walk");
        let written: u64 = lookup
            .pages
            .values()
            .map(|page| encoded_len(page).expect("page"))
            .sum();
        assert_eq!(index_charge.charged_back, read_back, "the lookup read-back");
        assert_eq!(
            price_a.written + price_b.written,
            i64::try_from(written).expect("written"),
            "the lookup pages written"
        );

        for limit in [None, Some(crate::MIN_RESOURCE_ARCHIVE_STEP_BYTES)] {
            let mut spend = spend(limit);
            for price in [&price_a, &price_b] {
                let (write, back) = ObjectCharge::unit(small, price).expect("unit");
                assert!(spend.fits(0, write, back), "{limit:?}");
                spend.take(0, write, back).expect("take");
            }
            assert!(!spend.forced, "{limit:?}");
            assert_eq!(spend.back, 2 * small + read_back, "{limit:?}");
            assert_eq!(spend.write, 2 * small + written, "{limit:?}");
        }
    }

    /// Fix round 1, N3: the fold reserve covers a prune that collapses the
    /// pages on an added key's path. Nine keys under `a` (R and X under
    /// `a5`, one under each other nibble 0-7) and one under `b`: the root
    /// and `a` are interior pages. A step updates R in place, priced on the
    /// index before its prune, then prunes the key under `a0`: `a` falls to
    /// 8 keys and folds into one leaf on R's path. The exact read-back of
    /// R's path (the root and the folded leaf) passes what R was priced
    /// at, and stays within that plus one key's reserve.
    #[test]
    fn the_fold_reserve_covers_a_prune_that_collapses_an_added_keys_path() {
        let store = Pages::default();
        let r = key("a5", 1);
        let pruned = key("a0", 1);
        let mut stored = vec![entry(&r, 1, 0, 1), entry(&key("a5", 2), 1, 1, 1)];
        for (ordinal, nibble) in (2_u16..).zip(["a0", "a1", "a2", "a3", "a4", "a6", "a7"]) {
            stored.push(entry(&key(nibble, 1), 1, ordinal, 1));
        }
        stored.push(entry(&key("b", 1), 1, 9, 1));
        let root = index(&store, stored);
        let frames = Frames::new().expect("frames");
        let reader = StepReader::at_head(None, &store);
        let mut index_charge = charge(&root);
        let r_new = entry(&r, 2, 0, 2);
        let price = index_charge
            .price(&reader, &frames, &r, encoded_len(&r_new).expect("r"))
            .expect("price R");
        index_charge.apply(price).expect("apply R");

        let mut edit = LookupEdit::new(&store, Some(&root));
        edit.prune(&[pruned]).expect("prune");
        edit.insert(vec![r_new]).expect("insert");
        let lookup = edit.finish().expect("finish");
        let exact = lookup_pages_read_back(&lookup.pages, &lookup.root, std::slice::from_ref(&r))
            .expect("walk");
        let folded = lookup
            .pages
            .values()
            .find(|page| page.prefix == "a")
            .expect("the prune folds `a` into one page");
        assert!(folded.children.is_empty(), "`a` is a leaf after the prune");
        assert!(
            exact > index_charge.charged_back,
            "the fold adds to R's read-back: {exact} against {}",
            index_charge.charged_back
        );
        assert!(
            exact <= index_charge.charged_back + frames.lookup_leaf_bound,
            "the reserve {} covers the fold: {exact} against {}",
            frames.lookup_leaf_bound,
            index_charge.charged_back
        );
    }
}
