//! The horizon filter of the resource archive (G-140): a binary trie over
//! the key digests of the `Outcome` and `Loss` records an archive horizon
//! cut and did not carry, keeping what the duplicate checks need of each.

use crate::{
    ResourceArchiveStore, ResourceError, ResourceTerminalArchivePayloadV1,
    ResourceTerminalArchiveRecordV1, ResourceTerminalRecordKeyV1, canonical_digest,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// Namespace of the pages of the horizon filter
/// ([`ResourceArchiveFilterPageV1`]).
pub const RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE: &str =
    "canwu.resource.archive.horizon-filter-page";
/// Entries a filter leaf holds before it splits in two by the next bit.
pub const MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES: usize = 64;
/// Longest bit prefix a filter page may sit at: the 128 bits of a filter
/// key.
pub const MAX_RESOURCE_ARCHIVE_FILTER_DEPTH: usize = 128;
/// Encoded size above which a filter page is refused before it is decoded.
/// A full leaf at the deepest prefix it can hold 64 keys at (122 bits)
/// encodes to about 3.5 KB.
pub const MAX_RESOURCE_ARCHIVE_FILTER_PAGE_BYTES: usize = 4 * 1024;

const RESOURCE_ARCHIVE_FILTER_PAGE_DOMAIN: &str = "canwu.resource.archive-horizon-filter-page.v1";
/// Characters of an `Outcome` filter entry: 32 hex of key digest, 16 hex of
/// request digest, and the applied flag.
const OUTCOME_ENTRY_CHARS: usize = 49;
/// Characters of a `Loss` filter entry: 32 hex of key digest and `1`.
const LOSS_ENTRY_CHARS: usize = 33;

/// A leaf page of the horizon filter: the entries of every filter key whose
/// digest starts with `prefix`, ordered by key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceArchiveFilterLeafV1 {
    /// Bit prefix, a string of `0` and `1`, at most
    /// [`MAX_RESOURCE_ARCHIVE_FILTER_DEPTH`] long.
    pub prefix: String,
    /// At most [`MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES`] entries, each
    /// `<32 hex key><16 hex request digest><0|1 applied>` (an `Outcome`) or
    /// `<32 hex key>1` (a `Loss`), ordered by their first 32 characters.
    pub entries: Vec<String>,
}

/// An interior page of the horizon filter: the child page of each next bit,
/// `None` where no key has it. Never two `None` children.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceArchiveFilterInteriorV1 {
    /// Bit prefix, a string of `0` and `1`, shorter than
    /// [`MAX_RESOURCE_ARCHIVE_FILTER_DEPTH`].
    pub prefix: String,
    /// The child at `prefix` + `0`.
    pub zero: Option<String>,
    /// The child at `prefix` + `1`.
    pub one: Option<String>,
}

/// One content-addressed page of the horizon filter, stored in
/// [`RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE`] under [`Self::id`]. A page is
/// interior if and only if more than
/// [`MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES`] keys share its prefix, so the
/// filter is a function of its set of entries.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ResourceArchiveFilterPageV1 {
    Leaf(ResourceArchiveFilterLeafV1),
    Interior(ResourceArchiveFilterInteriorV1),
}

impl ResourceArchiveFilterPageV1 {
    /// Content id of the page.
    pub fn id(&self) -> Result<String, ResourceError> {
        canonical_digest(RESOURCE_ARCHIVE_FILTER_PAGE_DOMAIN, self)
    }

    /// The page's bit prefix.
    #[must_use]
    pub fn prefix(&self) -> &str {
        match self {
            Self::Leaf(leaf) => &leaf.prefix,
            Self::Interior(interior) => &interior.prefix,
        }
    }
}

/// What the filter keeps of one key behind the horizon.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct FilterEntry {
    /// The first 128 bits of the key's lookup digest.
    pub(crate) key: [u8; 16],
    /// The first 64 bits of an outcome's request digest; `None` for a loss.
    pub(crate) request: Option<[u8; 8]>,
    /// Whether the outcome applied; always `true` for a loss.
    pub(crate) applied: bool,
}

impl FilterEntry {
    fn encode(&self) -> String {
        let mut text = hex(&self.key);
        match self.request {
            Some(request) => {
                text.push_str(&hex(&request));
                text.push(if self.applied { '1' } else { '0' });
            }
            None => text.push('1'),
        }
        text
    }

    fn decode(text: &str) -> Result<Self, ResourceError> {
        let malformed = || {
            ResourceError::InvalidDefinition(
                "resource archive filter entry is malformed".to_owned(),
            )
        };
        if !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(malformed());
        }
        let key = unhex::<16>(&text[..32.min(text.len())]).ok_or_else(malformed)?;
        match text.len() {
            OUTCOME_ENTRY_CHARS => Ok(Self {
                key,
                request: Some(unhex::<8>(&text[32..48]).ok_or_else(malformed)?),
                applied: match &text[48..] {
                    "1" => true,
                    "0" => false,
                    _ => return Err(malformed()),
                },
            }),
            LOSS_ENTRY_CHARS if &text[32..] == "1" => Ok(Self {
                key,
                request: None,
                applied: true,
            }),
            _ => Err(malformed()),
        }
    }

    fn encoded_len(&self) -> usize {
        if self.request.is_some() {
            OUTCOME_ENTRY_CHARS
        } else {
            LOSS_ENTRY_CHARS
        }
    }

    pub(crate) fn behind(&self) -> crate::ResourceArchiveBehindHorizonV1 {
        crate::ResourceArchiveBehindHorizonV1::Filtered {
            request_digest: self.request.map(|request| hex(&request)),
            applied: self.applied,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 {
        return None;
    }
    let mut out = [0_u8; N];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

fn bit(key: &[u8; 16], depth: usize) -> bool {
    (key[depth / 8] >> (7 - depth % 8)) & 1 == 1
}

fn bits_prefix(key: &[u8; 16], depth: usize) -> String {
    (0..depth)
        .map(|index| if bit(key, index) { '1' } else { '0' })
        .collect()
}

/// The filter key of a 64-character lookup digest: its first 128 bits.
pub(crate) fn filter_key(lookup_digest: &str) -> Result<[u8; 16], ResourceError> {
    lookup_digest
        .get(..32)
        .and_then(unhex::<16>)
        .ok_or_else(|| {
            ResourceError::InvalidDefinition(
                "resource archive lookup key digest is malformed".to_owned(),
            )
        })
}

/// The filter entry of one archived record, or `None` for a kind the filter
/// does not keep (anything but `Outcome` and `Loss`).
pub(crate) fn filter_entry_of(
    record: &ResourceTerminalArchiveRecordV1,
) -> Result<Option<FilterEntry>, ResourceError> {
    let key = filter_key(&crate::resource_archive_lookup_key_digest(&record.key)?)?;
    Ok(match (&record.key, &record.payload) {
        (
            ResourceTerminalRecordKeyV1::Outcome(_),
            ResourceTerminalArchivePayloadV1::Outcome(outcome),
        ) => Some(FilterEntry {
            key,
            request: Some(request_prefix(&outcome.request_digest)?),
            applied: outcome.status == crate::ResourceOperationStatus::Applied,
        }),
        (ResourceTerminalRecordKeyV1::Loss(_), _) => Some(FilterEntry {
            key,
            request: None,
            applied: true,
        }),
        _ => None,
    })
}

/// The first 64 bits of a request digest, as the filter keeps them.
pub(crate) fn request_prefix(request_digest: &str) -> Result<[u8; 8], ResourceError> {
    request_digest
        .get(..16)
        .filter(|text| {
            text.bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
        .and_then(unhex::<8>)
        .ok_or_else(|| {
            ResourceError::InvalidDefinition(
                "resource operation request digest is not a lowercase hex digest".to_owned(),
            )
        })
}

/// The encoded filter entry of one archived record: what a horizon's build
/// writes for it, or `None` for a kind the filter does not keep. Exposed so
/// that a host or test can build a filter with the crate's own code.
pub fn resource_archive_filter_entry(
    record: &ResourceTerminalArchiveRecordV1,
) -> Result<Option<String>, ResourceError> {
    Ok(filter_entry_of(record)?.map(|entry| entry.encode()))
}

/// A filter page as a lookup reads it: a leaf's entries in key order, or an
/// interior page's two children. In the object cache, children are found by
/// id, never by a direct link, so the cache may drop any page on its own; a
/// scope's [`ScopeFilterTree`] links the interior pages it holds for the
/// scope's life only.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum DecodedFilterPage {
    Leaf(Vec<FilterEntry>),
    Interior {
        zero: Option<String>,
        one: Option<String>,
    },
}

impl DecodedFilterPage {
    /// Approximate decoded size, as reported to the object cache.
    pub(crate) fn decoded_bytes(&self) -> u64 {
        match self {
            Self::Leaf(entries) => 48 + 26 * entries.len() as u64,
            Self::Interior { .. } => 48 + 2 * 88,
        }
    }
}

/// Checks a filter page against the prefix it was reached by and decodes it.
fn validate_filter_page(
    page: &ResourceArchiveFilterPageV1,
    prefix: &str,
) -> Result<DecodedFilterPage, ResourceError> {
    let malformed = |what: &str| {
        ResourceError::InvalidDefinition(format!("resource archive filter page {what}"))
    };
    if page.prefix() != prefix
        || prefix.len() > MAX_RESOURCE_ARCHIVE_FILTER_DEPTH
        || !prefix.bytes().all(|byte| byte == b'0' || byte == b'1')
    {
        return Err(malformed("is outside its prefix or deeper than 128 bits"));
    }
    match page {
        ResourceArchiveFilterPageV1::Leaf(leaf) => {
            if leaf.entries.is_empty()
                || leaf.entries.len() > MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES
            {
                return Err(malformed("is an empty or overfull leaf"));
            }
            let entries = leaf
                .entries
                .iter()
                .map(|text| FilterEntry::decode(text))
                .collect::<Result<Vec<_>, _>>()?;
            if !entries.windows(2).all(|pair| pair[0].key < pair[1].key)
                || entries
                    .iter()
                    .any(|entry| bits_prefix(&entry.key, prefix.len()) != prefix)
            {
                return Err(malformed("holds unordered, repeated, or foreign keys"));
            }
            Ok(DecodedFilterPage::Leaf(entries))
        }
        ResourceArchiveFilterPageV1::Interior(interior) => {
            if prefix.len() >= MAX_RESOURCE_ARCHIVE_FILTER_DEPTH
                || (interior.zero.is_none() && interior.one.is_none())
                || [&interior.zero, &interior.one]
                    .into_iter()
                    .flatten()
                    .any(|child| !crate::archive::is_object_digest(child))
            {
                return Err(malformed(
                    "is an interior page without children or too deep",
                ));
            }
            Ok(DecodedFilterPage::Interior {
                zero: interior.zero.clone(),
                one: interior.one.clone(),
            })
        }
    }
}

/// Loads and authenticates one filter page: bounded size, the id is the
/// digest of the page, and the page is well formed at `prefix`. `None` when
/// the store lacks it; the encoded size is returned beside the page.
pub(crate) fn find_filter_page(
    store: &dyn ResourceArchiveStore,
    id: &str,
    prefix: &str,
) -> Result<Option<(ResourceArchiveFilterPageV1, DecodedFilterPage, usize)>, ResourceError> {
    let Some(bytes) =
        store.load_resource_archive_object(RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, id)?
    else {
        return Ok(None);
    };
    if bytes.len() > MAX_RESOURCE_ARCHIVE_FILTER_PAGE_BYTES {
        return Err(ResourceError::InvalidDefinition(format!(
            "resource archive filter page {id} exceeds its size bound"
        )));
    }
    let page: ResourceArchiveFilterPageV1 = serde_json::from_slice(&bytes).map_err(|error| {
        ResourceError::InvalidDefinition(format!(
            "resource archive filter page {id} cannot be decoded: {error}"
        ))
    })?;
    if page.id()? != id {
        return Err(ResourceError::InvalidDefinition(format!(
            "resource archive filter page {id} is forged"
        )));
    }
    let decoded = validate_filter_page(&page, prefix)?;
    Ok(Some((page, decoded, bytes.len())))
}

pub(crate) fn load_filter_page(
    store: &dyn ResourceArchiveStore,
    id: &str,
    prefix: &str,
) -> Result<(ResourceArchiveFilterPageV1, DecodedFilterPage, usize), ResourceError> {
    find_filter_page(store, id, prefix)?.ok_or_else(|| {
        ResourceError::NotFound(format!("resource archive filter page {id} is missing"))
    })
}

/// Where a lookup finds its horizon filter pages and its window objects.
pub(crate) trait FilterPages {
    /// The root page `id`.
    fn root(&self, id: &str) -> Result<Arc<DecodedFilterPage>, ResourceError>;
    /// The page `id` below the root, at `prefix`.
    fn page(&self, id: &str, prefix: &str) -> Result<Arc<DecodedFilterPage>, ResourceError>;
    /// [`Self::page`], and whether it was read from the store (a miss of
    /// any cache).
    fn fetch(
        &self,
        id: &str,
        prefix: &str,
    ) -> Result<(Arc<DecodedFilterPage>, bool), ResourceError> {
        Ok((self.page(id, prefix)?, false))
    }
    /// The page source's count of interior evictions
    /// (`ArchiveObjectCache::interior_sweeps`): while it stands still, no
    /// interior page left the cache or lost its reference bit. 0 by default.
    fn sweeps(&self) -> u64 {
        0
    }
    /// A visit, from a scope's held tree, of a page whose cache state may
    /// differ from what [`Self::page`] would leave: what that call would do
    /// to the cache, without reading the store (W1, S4). Returns whether it
    /// put the page back in, with its reference bit clear. Nothing by
    /// default. A page the store lost mid-scope and the cache evicted is put
    /// back from the scope, so later scopes answer it from the cache until
    /// it is evicted again (S28; 0.32.0 failed the scope at this visit).
    fn touch(&self, _id: &str, _prefix: &str, _page: &Arc<DecodedFilterPage>) -> bool {
        false
    }
    /// The walk of `key` from the root page `root`: [`walk_from`] the root
    /// unless a source walks pages it holds itself (a boundary's scope,
    /// [`ScopeFilterTree`]). Every source answers the same.
    fn walk(&self, root: &str, key: &[u8; 16]) -> Result<Option<FilterEntry>, ResourceError> {
        walk_from(self, self.root(root)?, key, 0, &mut 0)
    }
    /// The window's lookup-index entry of `key_digest` under the head
    /// directory `directory_root`: the directory and every page on the
    /// key's path read and authenticated through `store`, unless a source
    /// holds them for its scope (G-142 Step 3,
    /// [`crate::horizon::ScopeWindow`]). Every source answers the same.
    fn window_lookup(
        &self,
        store: &dyn ResourceArchiveStore,
        directory_root: &str,
        key_digest: &str,
    ) -> Result<Option<crate::ResourceArchiveLookupEntryV1>, ResourceError> {
        let directory = crate::load_resource_archive_directory(store, directory_root)?;
        crate::find_resource_archive_lookup_entry(store, &directory.lookup_root, key_digest)
    }
}

/// Every page read through the store: the host lookups, which bypass the
/// cache.
pub(crate) struct StoreFilterPages<'a>(pub(crate) &'a dyn ResourceArchiveStore);

impl FilterPages for StoreFilterPages<'_> {
    fn root(&self, id: &str) -> Result<Arc<DecodedFilterPage>, ResourceError> {
        self.page(id, "")
    }

    fn page(&self, id: &str, prefix: &str) -> Result<Arc<DecodedFilterPage>, ResourceError> {
        load_filter_page(self.0, id, prefix).map(|(_, decoded, _)| Arc::new(decoded))
    }
}

/// Looks `key_digest` (a 64-character lookup digest) up in the filter at
/// `root`. A missing, forged, or malformed page is an error, never a miss.
pub(crate) fn find_filter_entry(
    pages: &dyn FilterPages,
    root: &str,
    key_digest: &str,
) -> Result<Option<FilterEntry>, ResourceError> {
    let key = filter_key(key_digest)?;
    pages.walk(root, &key)
}

/// The step of a walk at `page`, `depth` bits down: the answer of a leaf,
/// `None` where an interior page has no child on `key`'s next bit, or the
/// child's id.
enum Step<'p> {
    Answer(Option<FilterEntry>),
    Child(&'p str),
}

fn step<'p>(page: &'p DecodedFilterPage, key: &[u8; 16], depth: usize) -> Step<'p> {
    match page {
        DecodedFilterPage::Leaf(entries) => Step::Answer(
            entries
                .binary_search_by(|entry| entry.key.cmp(key))
                .ok()
                .map(|index| entries[index]),
        ),
        DecodedFilterPage::Interior { zero, one } => {
            match if bit(key, depth) { one } else { zero } {
                Some(child) => Step::Child(child),
                None => Step::Answer(None),
            }
        }
    }
}

/// The walk of `key` on from `page`, which sits `depth` bits down, taking
/// each page below it from `pages` at its prefix and counting them in
/// `fetched`.
pub(crate) fn walk_from<P: FilterPages + ?Sized>(
    pages: &P,
    page: Arc<DecodedFilterPage>,
    key: &[u8; 16],
    depth: usize,
    fetched: &mut u64,
) -> Result<Option<FilterEntry>, ResourceError> {
    let mut page = page;
    for depth in depth..=MAX_RESOURCE_ARCHIVE_FILTER_DEPTH {
        let child = match step(&page, key, depth) {
            Step::Answer(answer) => return Ok(answer),
            Step::Child(child) => child.to_owned(),
        };
        page = pages.page(&child, &bits_prefix(key, depth + 1))?;
        *fetched += 1;
    }
    Err(ResourceError::InvalidDefinition(
        "resource archive filter walk exceeded its depth".to_owned(),
    ))
}

/// The most interior pages below its root one [`ScopeFilterTree`] holds
/// (W1), **per root**: 65,536. The scope's total is bounded apart, by
/// [`MAX_SCOPE_HELD_BYTES`] across every tree and window it holds. A filter
/// of 10^6 keys has about 23,000 interior pages, one of 3·10^6 about
/// 68,000; 2,048 walks in one scope visit about 8,500 and 10,500 of them.
pub(crate) const MAX_SCOPE_HELD_FILTER_PAGES: u64 = 1 << 16;

/// The most bytes one scope (a boundary, a command admission, a diagnostic
/// scope) holds across all its filter trees and windows (W1 fix 1, CM
/// Design): 32 MiB, charged as [`HELD_FILTER_NODE_BYTES`] a held filter
/// page and an estimate of each held window object's decoded size. That is
/// at most about 120,000 filter pages, or about 11,000–22,000 lookup pages,
/// or a mix. It holds the working set of a 2,048-pass boundary at both
/// measured filter sizes (about 2.4 MB at 10^6 keys, 2.9 MB at 3·10^6) with
/// the window of an index of 10^6 records (about 9–18 MB), and is about
/// 0.5 % of CM's 6 GB peak. Past it, lookups take the uncached path and
/// answer the same. Each filter root page is held as before W1 and is not
/// charged (one page a root).
pub(crate) const MAX_SCOPE_HELD_BYTES: u64 = 32 << 20;

/// What one held filter page is charged: its tree node (56 bytes) and its
/// decoded page (224 bytes), which the object cache shares unless it
/// evicted it.
pub(crate) const HELD_FILTER_NODE_BYTES: u64 = 280;

/// The bytes the scopes created on one thread hold now, and their peak
/// since the last reset: how a test sees a boundary's scope, which is
/// private to the boundary. A boundary runs its systems on the calling
/// thread.
#[derive(Debug, Default)]
pub(crate) struct ThreadScopeBytes {
    live: std::sync::atomic::AtomicU64,
    peak: std::sync::atomic::AtomicU64,
}

impl ThreadScopeBytes {
    /// This thread's account.
    pub(crate) fn current() -> Arc<Self> {
        thread_local! {
            static BYTES: Arc<ThreadScopeBytes> = Arc::default();
        }
        BYTES.with(Arc::clone)
    }

    /// Bytes held now, and the peak since the last [`Self::reset_peak`].
    pub(crate) fn read(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.live.load(Relaxed), self.peak.load(Relaxed))
    }

    /// Sets the peak to the bytes held now.
    pub(crate) fn reset_peak(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        self.peak.store(self.live.load(Relaxed), Relaxed);
    }
}

/// The byte budget of one scope, kept in its slot and shared by every tree
/// and window of the scope; it dies with the slot, and its bytes leave the
/// thread's account when it does.
#[derive(Debug)]
pub(crate) struct ScopeHeldBudget {
    held: std::sync::atomic::AtomicU64,
    cap: u64,
    thread: Arc<ThreadScopeBytes>,
}

impl ScopeHeldBudget {
    pub(crate) fn new(cap: u64) -> Self {
        Self {
            held: std::sync::atomic::AtomicU64::new(0),
            cap,
            thread: ThreadScopeBytes::current(),
        }
    }

    /// Bytes held now.
    pub(crate) fn held_bytes(&self) -> u64 {
        self.held.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Takes `bytes` under the cap, if they fit.
    pub(crate) fn reserve(&self, bytes: u64) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let mut held = self.held.load(Relaxed);
        loop {
            let Some(next) = held.checked_add(bytes).filter(|next| *next <= self.cap) else {
                return false;
            };
            match self
                .held
                .compare_exchange_weak(held, next, Relaxed, Relaxed)
            {
                Ok(_) => break,
                Err(now) => held = now,
            }
        }
        let live = self.thread.live.fetch_add(bytes, Relaxed) + bytes;
        self.thread.peak.fetch_max(live, Relaxed);
        true
    }
}

impl Drop for ScopeHeldBudget {
    fn drop(&mut self) {
        self.thread
            .live
            .fetch_sub(*self.held.get_mut(), std::sync::atomic::Ordering::Relaxed);
    }
}

/// [`HeldFilterPage::seen`] of a page whose cache entry has its reference
/// bit clear (just inserted): its next visit touches the cache, as 0.32.0's
/// next `get` would set the bit.
const MUST_TOUCH: u64 = u64::MAX;

/// One interior filter page a scope holds, with the children that walks in
/// the scope already reached through it. A child is linked here only after
/// it was read and checked at its position's prefix, which is the same for
/// every key that reaches it, and its id is the one this page names there.
///
/// `seen` is the cache's interior-sweep count at the page's last contact
/// with the cache, when that contact left it cached with its bit set
/// ([`MUST_TOUCH`] when it left the bit clear). A held visit touches the
/// cache only when the count has moved since (or the bit was left clear):
/// otherwise 0.32.0's `get` of it would change nothing. Exact on one
/// thread; with forks on other threads sharing the cache, up to
/// interleaving (the same operations, in an order 0.32.0 could produce).
/// It rests on interior pages staying in the interior tier, which only a
/// host breaking the cache contract could change.
pub(crate) struct HeldFilterPage {
    page: Arc<DecodedFilterPage>,
    seen: std::sync::atomic::AtomicU64,
    children: [std::sync::OnceLock<Box<HeldFilterPage>>; 2],
}

impl HeldFilterPage {
    const fn new(page: Arc<DecodedFilterPage>, seen: u64) -> Self {
        Self {
            page,
            seen: std::sync::atomic::AtomicU64::new(seen),
            children: [std::sync::OnceLock::new(), std::sync::OnceLock::new()],
        }
    }
}

/// What a walk through a [`ScopeFilterTree`] used.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScopeWalkCounts {
    /// Pages below the root taken from the tree.
    pub(crate) held: u64,
    /// Pages below the root taken from the page source: the object cache,
    /// or the store on its miss.
    pub(crate) fetched: u64,
}

/// The filter pages one scope (a boundary, a command admission, a
/// diagnostic scope) holds from one root, decoded and linked (W1): the root
/// and the interior pages its walks visited, up to a cap per root and the
/// scope's byte budget. A walk follows the links without the object cache;
/// a page not held yet comes from the page source and, if interior and
/// under both caps, is linked in. Leaves are never held: in 2,048 walks of
/// a large filter few leaves are reached twice, so holding them would cost
/// a node per walk to save almost no fetch. Nothing in it outlives the
/// scope.
pub(crate) struct ScopeFilterTree {
    root: HeldFilterPage,
    held: std::sync::atomic::AtomicU64,
    cap: u64,
    budget: Arc<ScopeHeldBudget>,
}

impl ScopeFilterTree {
    /// A tree of `root`, holding at most `cap` interior pages below it,
    /// charged to `budget`.
    pub(crate) const fn new(
        root: Arc<DecodedFilterPage>,
        cap: u64,
        budget: Arc<ScopeHeldBudget>,
    ) -> Self {
        Self {
            root: HeldFilterPage::new(root, 0),
            held: std::sync::atomic::AtomicU64::new(0),
            cap,
            budget,
        }
    }

    /// The root page.
    pub(crate) fn root(&self) -> Arc<DecodedFilterPage> {
        self.root.page.clone()
    }

    /// The bytes its linked nodes account for, recounted by walking the
    /// links rather than from the budget or the place count (for the
    /// diagnostics).
    pub(crate) fn recounted_bytes(&self) -> u64 {
        let mut linked = 0;
        let mut pending = vec![&self.root];
        while let Some(node) = pending.pop() {
            for child in node.children.iter().filter_map(std::sync::OnceLock::get) {
                linked += 1;
                pending.push(child);
            }
        }
        linked * HELD_FILTER_NODE_BYTES
    }

    /// How many interior pages below the root it holds.
    pub(crate) fn held_pages(&self) -> u64 {
        self.held.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Takes one place under the cap and in the scope's budget, if both have
    /// room; a place the budget refuses is given back.
    fn reserve(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let mut held = self.held.load(Relaxed);
        loop {
            if held >= self.cap {
                return false;
            }
            match self
                .held
                .compare_exchange_weak(held, held + 1, Relaxed, Relaxed)
            {
                Ok(_) => break,
                Err(now) => held = now,
            }
        }
        if self.budget.reserve(HELD_FILTER_NODE_BYTES) {
            return true;
        }
        self.held.fetch_sub(1, Relaxed);
        false
    }

    /// The walk of `key`: through the held pages, then through `pages` (at
    /// each page's prefix, as [`walk_from`] reads them), linking each
    /// interior page it reads while the caps allow. Answers as
    /// [`walk_from`] from the root does.
    pub(crate) fn walk<P: FilterPages + ?Sized>(
        &self,
        pages: &P,
        key: &[u8; 16],
        counts: &mut ScopeWalkCounts,
    ) -> Result<Option<FilterEntry>, ResourceError> {
        use std::sync::atomic::Ordering::Relaxed;
        let mut held = &self.root;
        for depth in 0..=MAX_RESOURCE_ARCHIVE_FILTER_DEPTH {
            let child = match step(&held.page, key, depth) {
                Step::Answer(answer) => return Ok(answer),
                Step::Child(child) => child,
            };
            let slot = &held.children[usize::from(bit(key, depth))];
            if let Some(next) = slot.get() {
                let now = pages.sweeps();
                if next.seen.load(Relaxed) != now {
                    let reinserted = pages.touch(child, &bits_prefix(key, depth + 1), &next.page);
                    next.seen
                        .store(if reinserted { MUST_TOUCH } else { now }, Relaxed);
                }
                counts.held += 1;
                held = next;
                continue;
            }
            let now = pages.sweeps();
            let (page, from_store) = pages.fetch(child, &bits_prefix(key, depth + 1))?;
            counts.fetched += 1;
            if matches!(page.as_ref(), DecodedFilterPage::Interior { .. }) && self.reserve() {
                // A store read inserted the page with its bit clear; a cache
                // hit set it.
                let seen = if from_store { MUST_TOUCH } else { now };
                // A concurrent walk may have linked the same page first:
                // the page is content-addressed, so either is the page.
                held = slot.get_or_init(|| Box::new(HeldFilterPage::new(page, seen)));
                continue;
            }
            return walk_from(pages, page, key, depth + 1, &mut counts.fetched);
        }
        Err(ResourceError::InvalidDefinition(
            "resource archive filter walk exceeded its depth".to_owned(),
        ))
    }
}

/// A node of a filter being extended in memory: a stored page not read, or
/// a page this extension rewrites.
enum Node {
    Stored(String),
    Leaf(Vec<FilterEntry>),
    Interior {
        children: [Option<Box<Node>>; 2],
        /// The page ids of the filter in force at the children's positions,
        /// for telling the pages of earlier steps apart.
        in_force: [Option<String>; 2],
    },
}

fn leaf_bytes(depth: usize, entries: &[FilterEntry]) -> u64 {
    // {"prefix":"…","entries":["…",…]}: each entry is quoted, and all but
    // the last take a comma.
    let entries: usize = entries.iter().map(|entry| entry.encoded_len() + 3).sum();
    (26 + depth + entries.saturating_sub(1)) as u64
}

fn interior_bytes(depth: usize, zero: bool, one: bool) -> u64 {
    // {"prefix":"…","zero":"…"|null,"one":"…"|null}
    let child = |present: bool| if present { 66 } else { 4 };
    (28 + depth + child(zero) + child(one)) as u64
}

/// An extension of the horizon filter: inserts entries copy-on-write into
/// the tree at a root, reading the pages on their paths, and reports the
/// pages written, the bytes read and about to be written, and the pages of
/// earlier steps it replaced.
pub(crate) struct FilterExtension<'a> {
    store: &'a dyn ResourceArchiveStore,
    root: Option<Node>,
    in_force_root: Option<String>,
    /// Stored pages this extension read and rewrote, with whether the filter
    /// in force holds them at their position.
    replaced: BTreeMap<String, bool>,
    /// Stored pages read but not changed yet, by prefix, with the bytes
    /// their rewrite will cost. A page is charged when an insert first
    /// changes it: an insert of an entry already there changes nothing, and
    /// `finish` drops a page rewritten to its own id (G-140 test 26).
    uncharged: BTreeMap<String, u64>,
    /// Keys the extension added (not counting entries it replaced).
    pub(crate) added: u64,
    /// Bytes of stored pages read.
    pub(crate) read_bytes: u64,
    /// Encoded bytes of the pages the extension will write.
    pub(crate) write_bytes: u64,
}

impl<'a> FilterExtension<'a> {
    /// An extension of the filter at `root`, inside an advance whose filter
    /// in force is `in_force_root`. Outside an advance pass the same root
    /// twice.
    pub(crate) fn new(
        store: &'a dyn ResourceArchiveStore,
        root: Option<&str>,
        in_force_root: Option<&str>,
    ) -> Self {
        Self {
            store,
            root: root.map(|id| Node::Stored(id.to_owned())),
            in_force_root: in_force_root.map(str::to_owned),
            replaced: BTreeMap::new(),
            uncharged: BTreeMap::new(),
            added: 0,
            read_bytes: 0,
            write_bytes: 0,
        }
    }

    /// Adds one entry. An equal entry already there is a no-op and costs no
    /// write; another entry with the same key is replaced by this one.
    pub(crate) fn insert(&mut self, entry: FilterEntry) -> Result<(), ResourceError> {
        let mut root = self.root.take();
        let in_force = self.in_force_root.clone();
        let result = match &mut root {
            None => {
                self.write_bytes += leaf_bytes(0, &[entry]);
                self.added += 1;
                root = Some(Node::Leaf(vec![entry]));
                Ok(())
            }
            Some(node) => self
                .insert_at(node, &mut String::new(), in_force, entry)
                .map(|_| ()),
        };
        self.root = root;
        result
    }

    /// Charges the rewrite of the stored page at `prefix` the first time an
    /// insert changes it. Pages this extension made were charged when made.
    fn charge(&mut self, prefix: &str) {
        if let Some(bytes) = self.uncharged.remove(prefix) {
            self.write_bytes += bytes;
        }
    }

    fn materialize(
        &mut self,
        node: &mut Node,
        prefix: &str,
        in_force: Option<&str>,
    ) -> Result<(), ResourceError> {
        let Node::Stored(id) = node else {
            return Ok(());
        };
        let id = id.clone();
        let depth = prefix.len();
        let (_, decoded, bytes) = load_filter_page(self.store, &id, prefix)?;
        self.read_bytes += bytes as u64;
        let current = in_force == Some(id.as_str());
        self.replaced.insert(id.clone(), current);
        *node = match decoded {
            DecodedFilterPage::Leaf(entries) => {
                self.uncharged
                    .insert(prefix.to_owned(), leaf_bytes(depth, &entries));
                Node::Leaf(entries)
            }
            DecodedFilterPage::Interior { zero, one } => {
                self.uncharged.insert(
                    prefix.to_owned(),
                    interior_bytes(depth, zero.is_some(), one.is_some()),
                );
                // Below a page the filter in force holds at this position,
                // its children are the filter in force's too; below one an
                // earlier step wrote, read the page in force here to learn
                // them.
                let in_force_children = if current {
                    [zero.clone(), one.clone()]
                } else {
                    match in_force {
                        Some(in_force) => match load_filter_page(self.store, in_force, prefix) {
                            Ok((_, DecodedFilterPage::Interior { zero, one }, bytes)) => {
                                self.read_bytes += bytes as u64;
                                [zero, one]
                            }
                            Ok((_, DecodedFilterPage::Leaf(_), bytes)) => {
                                self.read_bytes += bytes as u64;
                                [None, None]
                            }
                            Err(error) => return Err(error),
                        },
                        None => [None, None],
                    }
                };
                Node::Interior {
                    children: [
                        zero.map(|id| Box::new(Node::Stored(id))),
                        one.map(|id| Box::new(Node::Stored(id))),
                    ],
                    in_force: in_force_children,
                }
            }
        };
        Ok(())
    }

    /// Inserts `entry` below `node`, the page at `prefix`. Returns whether
    /// the insert changed the subtree; a changed page and every page above
    /// it are charged.
    fn insert_at(
        &mut self,
        node: &mut Node,
        prefix: &mut String,
        in_force: Option<String>,
        entry: FilterEntry,
    ) -> Result<bool, ResourceError> {
        let depth = prefix.len();
        self.materialize(node, prefix, in_force.as_deref())?;
        match node {
            Node::Stored(_) => unreachable!("materialized above"),
            Node::Leaf(entries) => {
                match entries.binary_search_by(|current| current.key.cmp(&entry.key)) {
                    Ok(index) => {
                        if entries[index] == entry {
                            return Ok(false);
                        }
                        entries[index] = entry;
                        self.charge(prefix);
                    }
                    Err(index) => {
                        self.charge(prefix);
                        entries.insert(index, entry);
                        self.added += 1;
                        self.write_bytes += entry.encoded_len() as u64 + 3;
                        if entries.len() > MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES {
                            let entries = std::mem::take(entries);
                            self.write_bytes =
                                self.write_bytes.saturating_sub(leaf_bytes(depth, &entries));
                            let (split, bytes) = split_leaf(entries, depth)?;
                            self.write_bytes += bytes;
                            *node = split;
                        }
                    }
                }
                Ok(true)
            }
            Node::Interior { children, in_force } => {
                let side = usize::from(bit(&entry.key, depth));
                let child_in_force = in_force[side].clone();
                let changed = if let Some(child) = &mut children[side] {
                    prefix.push(if side == 1 { '1' } else { '0' });
                    let changed = self.insert_at(child, prefix, child_in_force, entry);
                    prefix.pop();
                    changed?
                } else {
                    self.write_bytes += leaf_bytes(depth + 1, &[entry]) + 62;
                    self.added += 1;
                    children[side] = Some(Box::new(Node::Leaf(vec![entry])));
                    true
                };
                if changed {
                    self.charge(prefix);
                }
                Ok(changed)
            }
        }
    }

    /// Writes the extension out: the new root and count change, the pages
    /// to store, and the stored pages the new root no longer reaches, split
    /// into those the filter in force holds and those an earlier step of the
    /// same advance wrote.
    pub(crate) fn finish(self) -> Result<FilterExtensionResult, ResourceError> {
        let mut pages = BTreeMap::new();
        let root = match self.root {
            Some(node) => Some(emit_node(node, &mut String::new(), &mut pages)?),
            None => None,
        };
        let mut superseded_staged = BTreeSet::new();
        let mut superseded = BTreeSet::new();
        for (id, in_force) in self.replaced {
            if pages.contains_key(&id) {
                // Rewritten to the same id: neither new nor superseded.
                pages.remove(&id);
                continue;
            }
            if !in_force {
                superseded_staged.insert(id.clone());
            }
            superseded.insert(id);
        }
        Ok(FilterExtensionResult {
            root,
            added: self.added,
            pages,
            superseded_staged,
            superseded,
        })
    }
}

/// What a filter extension writes.
pub(crate) struct FilterExtensionResult {
    pub(crate) root: Option<String>,
    pub(crate) added: u64,
    pub(crate) pages: BTreeMap<String, ResourceArchiveFilterPageV1>,
    /// Pages an earlier step of the advance wrote that the new root no
    /// longer reaches. Pages of the filter in force are never listed.
    pub(crate) superseded_staged: BTreeSet<String>,
    /// Every stored page the new root no longer reaches.
    pub(crate) superseded: BTreeSet<String>,
}

fn split_leaf(entries: Vec<FilterEntry>, depth: usize) -> Result<(Node, u64), ResourceError> {
    if entries.len() <= MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES {
        let bytes = leaf_bytes(depth, &entries);
        return Ok((Node::Leaf(entries), bytes));
    }
    if depth >= MAX_RESOURCE_ARCHIVE_FILTER_DEPTH {
        return Err(ResourceError::InvalidDefinition(
            "resource archive filter keys share one complete key".to_owned(),
        ));
    }
    let (one, zero): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|entry| bit(&entry.key, depth));
    let mut bytes = interior_bytes(depth, !zero.is_empty(), !one.is_empty());
    let mut child = |side: Vec<FilterEntry>| -> Result<Option<Box<Node>>, ResourceError> {
        if side.is_empty() {
            return Ok(None);
        }
        let (node, size) = split_leaf(side, depth + 1)?;
        bytes += size;
        Ok(Some(Box::new(node)))
    };
    let zero = child(zero)?;
    let one = child(one)?;
    Ok((
        Node::Interior {
            children: [zero, one],
            in_force: [None, None],
        },
        bytes,
    ))
}

fn emit_node(
    node: Node,
    prefix: &mut String,
    pages: &mut BTreeMap<String, ResourceArchiveFilterPageV1>,
) -> Result<String, ResourceError> {
    let page = match node {
        Node::Stored(id) => return Ok(id),
        Node::Leaf(entries) => ResourceArchiveFilterPageV1::Leaf(ResourceArchiveFilterLeafV1 {
            prefix: prefix.clone(),
            entries: entries.iter().map(FilterEntry::encode).collect(),
        }),
        Node::Interior { children, .. } => {
            let [zero, one] = children;
            let mut child = |node: Option<Box<Node>>, bit: char| -> Result<_, ResourceError> {
                node.map(|node| {
                    prefix.push(bit);
                    let id = emit_node(*node, prefix, pages);
                    prefix.pop();
                    id
                })
                .transpose()
            };
            let zero = child(zero, '0')?;
            let one = child(one, '1')?;
            ResourceArchiveFilterPageV1::Interior(ResourceArchiveFilterInteriorV1 {
                prefix: prefix.clone(),
                zero,
                one,
            })
        }
    };
    let id = page.id()?;
    pages.insert(id.clone(), page);
    Ok(id)
}

/// A prepared extension of the horizon filter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedResourceArchiveFilterV1 {
    /// Root page after the extension, or `None` for an empty filter.
    pub root: Option<String>,
    /// Keys the extension added.
    pub added: u64,
    /// New pages by id.
    pub pages: BTreeMap<String, ResourceArchiveFilterPageV1>,
    /// Stored pages the new root no longer reaches.
    pub superseded: BTreeSet<String>,
}

/// Extends the horizon filter at `root` with encoded entries
/// ([`resource_archive_filter_entry`]), in any order, reading the pages on
/// their paths from `store`. The crate's own insert, split and page
/// encoding, which every horizon build uses; the result depends only on the
/// filter's entries, never on their order or batching.
pub fn extend_resource_archive_filter(
    store: &dyn ResourceArchiveStore,
    root: Option<&str>,
    entries: &[String],
) -> Result<PreparedResourceArchiveFilterV1, ResourceError> {
    let mut extension = FilterExtension::new(store, root, root);
    for entry in entries {
        extension.insert(FilterEntry::decode(entry)?)?;
    }
    let result = extension.finish()?;
    Ok(PreparedResourceArchiveFilterV1 {
        root: result.root,
        added: result.added,
        pages: result.pages,
        superseded: result.superseded,
    })
}

/// Adds to `pages` the id of every filter page reachable from `root`,
/// authenticating each. A page already in `pages` is not walked again. A
/// missing page is an error.
pub(crate) fn collect_filter_pages(
    store: &dyn ResourceArchiveStore,
    root: &str,
    pages: &mut BTreeSet<String>,
) -> Result<(), ResourceError> {
    let mut queue = VecDeque::from([(root.to_owned(), String::new())]);
    while let Some((id, prefix)) = queue.pop_front() {
        if !pages.insert(id.clone()) {
            continue;
        }
        let (_, decoded, _) = load_filter_page(store, &id, &prefix)?;
        if let DecodedFilterPage::Interior { zero, one } = decoded {
            for (child, bit) in [(zero, '0'), (one, '1')] {
                if let Some(child) = child {
                    queue.push_back((child, format!("{prefix}{bit}")));
                }
            }
        }
    }
    Ok(())
}

/// Every key of the filter at `root`, with the pages read, checking that
/// each interior page covers more than
/// [`MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES`] keys.
pub(crate) fn audit_filter(
    store: &dyn ResourceArchiveStore,
    id: &str,
    prefix: &mut String,
) -> Result<u64, ResourceError> {
    let (_, decoded, _) = load_filter_page(store, id, prefix)?;
    match decoded {
        DecodedFilterPage::Leaf(entries) => Ok(entries.len() as u64),
        DecodedFilterPage::Interior { zero, one } => {
            let mut count = 0_u64;
            for (child, bit) in [(zero, '0'), (one, '1')] {
                if let Some(child) = child {
                    prefix.push(bit);
                    count += audit_filter(store, &child, prefix)?;
                    prefix.pop();
                }
            }
            if count <= MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES as u64 {
                return Err(ResourceError::InvalidDefinition(
                    "resource archive filter interior page covers too few keys".to_owned(),
                ));
            }
            Ok(count)
        }
    }
}

#[cfg(test)]
// Measured figures are printed and compared as floats; the counts stay far
// below 2^52.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_wrap)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct MemoryStore(RefCell<BTreeMap<(String, String), Vec<u8>>>);

    impl ResourceArchiveStore for MemoryStore {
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
            _handle: &crate::ResourceArchiveRetentionHandleV1,
        ) -> Result<(), ResourceError> {
            Ok(())
        }
        fn finalize_resource_archive_retention(
            &self,
            _handle_id: &str,
            _phase: crate::ResourceArchiveRetentionPhaseV1,
        ) -> Result<(), ResourceError> {
            Ok(())
        }
    }

    fn store_pages(store: &MemoryStore, pages: &BTreeMap<String, ResourceArchiveFilterPageV1>) {
        for (id, page) in pages {
            store
                .store_resource_archive_object(
                    RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
                    id,
                    &serde_json::to_vec(page).expect("encodes"),
                )
                .expect("stores");
        }
    }

    /// A deterministic 64-bit generator (splitmix64), so the test needs no
    /// dependency.
    struct Seed(u64);

    impl Seed {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn entry(&mut self) -> FilterEntry {
            let mut key = [0_u8; 16];
            key[..8].copy_from_slice(&self.next().to_be_bytes());
            key[8..].copy_from_slice(&self.next().to_be_bytes());
            let request = self.next();
            if request.is_multiple_of(2) {
                FilterEntry {
                    key,
                    request: Some(request.to_be_bytes()),
                    applied: request.is_multiple_of(3),
                }
            } else {
                FilterEntry {
                    key,
                    request: None,
                    applied: true,
                }
            }
        }
    }

    /// Test 16 (N4): a full leaf at a 122-bit prefix fits its page and
    /// loads; a 65th entry splits it in two; malformed pages are refused.
    #[test]
    fn a_full_filter_leaf_fits_its_page_and_loads() {
        // 64 keys that share their first 122 bits and differ in the last 6.
        let prefix_key = [0xa5_u8; 16];
        let entries: Vec<FilterEntry> = (0_u8..64)
            .map(|low| {
                let mut key = prefix_key;
                key[15] = (key[15] & 0b1100_0000) | low;
                FilterEntry {
                    key,
                    request: Some([low; 8]),
                    applied: low % 2 == 0,
                }
            })
            .collect();
        let depth = 122;
        let prefix = bits_prefix(&prefix_key, depth);
        let page = ResourceArchiveFilterPageV1::Leaf(ResourceArchiveFilterLeafV1 {
            prefix: prefix.clone(),
            entries: entries.iter().map(FilterEntry::encode).collect(),
        });
        let bytes = serde_json::to_vec(&page).expect("encodes");
        assert!(
            bytes.len() <= MAX_RESOURCE_ARCHIVE_FILTER_PAGE_BYTES,
            "{}",
            bytes.len()
        );
        assert_eq!(bytes.len() as u64, leaf_bytes(depth, &entries));
        let store = MemoryStore::default();
        let id = page.id().expect("id");
        store_pages(&store, &BTreeMap::from([(id.clone(), page.clone())]));
        let (_, decoded, _) = load_filter_page(&store, &id, &prefix).expect("loads");
        assert_eq!(decoded, DecodedFilterPage::Leaf(entries.clone()));

        // Every key of a full filter is found, through the crate's walk.
        let encoded: Vec<String> = entries.iter().map(FilterEntry::encode).collect();
        let extended = extend_resource_archive_filter(&store, None, &encoded).expect("extends");
        store_pages(&store, &extended.pages);
        let root = extended.root.expect("a root");
        for entry in &entries {
            let digest = format!("{}{}", hex(&entry.key), "0".repeat(32));
            assert_eq!(
                find_filter_entry(&StoreFilterPages(&store), &root, &digest).expect("walks"),
                Some(*entry)
            );
        }

        // A 65th entry under the same 121 bits splits the leaf in two by
        // the next bit.
        let mut extra = prefix_key;
        extra[15] ^= 0b0100_0000;
        let extra = FilterEntry {
            key: extra,
            request: None,
            applied: true,
        };
        let mut sixty_five = entries.clone();
        sixty_five.push(extra);
        sixty_five.sort();
        let (split, _) = split_leaf(sixty_five, 121).expect("splits");
        let Node::Interior { children, .. } = split else {
            panic!("65 entries make an interior page");
        };
        let [Some(zero), Some(one)] = children else {
            panic!("the split has two children");
        };
        let count = |node: &Node| match node {
            Node::Leaf(entries) => entries.len(),
            _ => panic!("children of the split are leaves"),
        };
        assert_eq!(count(&zero) + count(&one), 65);

        // Malformed pages are refused by the loader.
        let mut bad_entries = page.clone();
        if let ResourceArchiveFilterPageV1::Leaf(leaf) = &mut bad_entries {
            leaf.entries[0].push('x');
        }
        assert!(validate_filter_page(&bad_entries, &prefix).is_err());
        let too_deep = ResourceArchiveFilterPageV1::Leaf(ResourceArchiveFilterLeafV1 {
            prefix: "0".repeat(129),
            entries: vec![
                FilterEntry {
                    key: [0; 16],
                    request: None,
                    applied: true,
                }
                .encode(),
            ],
        });
        assert!(validate_filter_page(&too_deep, &"0".repeat(129)).is_err());
        let childless = ResourceArchiveFilterPageV1::Interior(ResourceArchiveFilterInteriorV1 {
            prefix: String::new(),
            zero: None,
            one: None,
        });
        assert!(validate_filter_page(&childless, "").is_err());
    }

    /// Builds `keys` filter keys from a fixed seed in batches of `batch`,
    /// and returns the stored bytes added a key in each batch, counted with
    /// 64 B per stored object (pages written less pages superseded).
    ///
    /// After every batch it checks the canonical shape on the pages the
    /// batch wrote (the others keep theirs): each interior page's children
    /// sit at its prefix plus one bit, and a page is interior if and only if
    /// more than 64 keys share its prefix. A fan-out above 2, or an
    /// overflowing leaf split two bits deep at once, fails here.
    fn run_batches(seed: u64, keys: usize, batch: usize) -> Vec<f64> {
        let store = MemoryStore::default();
        let mut generator = Seed(seed);
        let mut root: Option<String> = None;
        // Per stored page: its prefix, the keys below it, and its bytes.
        let mut known: BTreeMap<String, (String, usize, u64)> = BTreeMap::new();
        let mut per_key = Vec::new();
        for _ in 0..keys / batch {
            let entries: Vec<String> = (0..batch).map(|_| generator.entry().encode()).collect();
            let extended =
                extend_resource_archive_filter(&store, root.as_deref(), &entries).expect("extends");
            store_pages(&store, &extended.pages);
            let mut added = 0_i64;
            // Children before parents: a page's prefix is longer.
            let mut pages: Vec<_> = extended.pages.iter().collect();
            pages.sort_by_key(|(_, page)| std::cmp::Reverse(page.prefix().len()));
            for (id, page) in pages {
                let bytes = serde_json::to_vec(page).expect("encodes").len() as u64;
                load_filter_page(&store, id, page.prefix()).expect("valid page");
                let count = match page {
                    ResourceArchiveFilterPageV1::Leaf(leaf) => leaf.entries.len(),
                    ResourceArchiveFilterPageV1::Interior(interior) => {
                        let mut count = 0;
                        for (child, bit) in [(&interior.zero, '0'), (&interior.one, '1')] {
                            if let Some(child) = child {
                                let (prefix, keys, _) = &known[child];
                                assert_eq!(prefix, &format!("{}{bit}", interior.prefix));
                                count += keys;
                            }
                        }
                        assert!(
                            count > MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES,
                            "a page is interior only above 64 keys"
                        );
                        count
                    }
                };
                known.insert(id.clone(), (page.prefix().to_owned(), count, bytes));
                added += (bytes + 64) as i64;
            }
            for id in &extended.superseded {
                let (_, _, bytes) = known.remove(id).expect("a superseded page was known");
                added -= (bytes + 64) as i64;
            }
            root = extended.root;
            assert_eq!(
                known[root.as_deref().expect("root")].1,
                per_key.len() * batch + batch,
                "the root covers every key"
            );
            per_key.push(added as f64 / batch as f64);
        }
        per_key
    }

    fn worst_mean(values: &[f64], window: usize) -> f64 {
        values
            .windows(window)
            .map(|window| window.iter().sum::<f64>() / window.len() as f64)
            .fold(0.0, f64::max)
    }

    /// Test 24 (B5, B8, N9, N14): the binary filter's growth per key does
    /// not wave, and its shape is canonical after every batch.
    #[test]
    fn the_filter_growth_per_key_does_not_wave() {
        let thousand = run_batches(24, 400_000, 1_000);
        let worst_batch = thousand.iter().copied().fold(0.0, f64::max);
        let worst_twelve = worst_mean(&thousand, 12);
        println!(
            "1,000-key batches: worst batch {worst_batch:.1} B a key, worst 12-batch mean {worst_twelve:.1} B a key"
        );
        assert!(worst_batch <= 80.0, "{worst_batch}");
        assert!(worst_twelve <= 72.0, "{worst_twelve}");
        let hundred = run_batches(25, 60_000, 100);
        let worst_twelve = worst_mean(&hundred, 12);
        println!("100-key batches: worst 12-batch mean {worst_twelve:.1} B a key");
        assert!(worst_twelve <= 77.0, "{worst_twelve}");
    }
}
