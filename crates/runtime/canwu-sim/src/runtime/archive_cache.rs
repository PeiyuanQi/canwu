//! The archive attachment (G-140, S28): the host's archive provider and a
//! decoded-object cache kept together, so a cache is never paired with
//! another store's provider.
//!
//! All of it is host context: never serialized, never hashed, and it never
//! changes an answer while the attached store is intact.

use super::{CanwuError, PluginArchiveObjectProvider};
use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

/// The default cap of an attachment's [`ArchiveObjectCache`]: 128 MiB of
/// decoded objects, as their inserters report them.
pub const DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES: u64 = 128 * 1024 * 1024;

/// A decoded archive object, shared between the cache and its readers.
type ArchiveObject = Arc<dyn Any + Send + Sync>;

/// The host's archive provider and its object cache, one per attached store.
///
/// [`crate::Simulation::set_plugin_archive_object_provider`] makes a new
/// attachment each call, so a new store always starts with a new, empty
/// cache at the default cap. [`crate::Simulation::fork`] shares the
/// attachment, provider and cache both. A run with no store attached holds
/// an attachment that serves nothing and has no cache.
pub struct ArchiveAttachment {
    provider: Arc<dyn PluginArchiveObjectProvider + Send + Sync>,
    cache: ArchiveObjectCache,
    attached: bool,
}

impl ArchiveAttachment {
    /// The attachment of a run with no store: the `()` provider, no cache.
    pub(super) fn detached() -> Self {
        Self {
            provider: Arc::new(()),
            cache: ArchiveObjectCache::new(DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES),
            attached: false,
        }
    }

    /// A new attachment of `provider`, with an empty cache at the default
    /// cap.
    pub(super) fn attached(provider: Arc<dyn PluginArchiveObjectProvider + Send + Sync>) -> Self {
        Self {
            provider,
            cache: ArchiveObjectCache::new(DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES),
            attached: true,
        }
    }

    /// The attached provider; the `()` provider, which serves nothing, when
    /// no store is attached.
    #[must_use]
    pub fn provider(&self) -> &(dyn PluginArchiveObjectProvider + Send + Sync) {
        self.provider.as_ref()
    }

    /// A shared handle on the attached provider.
    #[cfg(feature = "continuation-gate")]
    pub(super) fn provider_arc(&self) -> Arc<dyn PluginArchiveObjectProvider + Send + Sync> {
        Arc::clone(&self.provider)
    }

    /// The attachment's cache, or `None` with no store attached.
    #[must_use]
    pub fn cache(&self) -> Option<&ArchiveObjectCache> {
        self.attached.then_some(&self.cache)
    }

    /// Whether a host store is attached.
    #[must_use]
    pub const fn is_attached(&self) -> bool {
        self.attached
    }

    /// Sets the cache's cap; see [`ArchiveObjectCache::cap_bytes`].
    pub(super) fn set_cache_cap_bytes(&self, cap: u64) {
        self.cache.set_cap_bytes(cap);
    }
}

impl std::fmt::Debug for ArchiveAttachment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ArchiveAttachment")
            .field("attached", &self.attached)
            .field("cache", &self.cache)
            .finish_non_exhaustive()
    }
}

/// Which eviction tier a cached object is in (review r1a, R5): leaves go
/// first, interior pages only when no leaf is left. A walk to any leaf
/// reads every interior page above it, so the interior pages are worth more
/// cached bytes than the leaves under them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum ArchiveObjectTier {
    /// Evicted first: leaf pages and any object [`ArchiveObjectCache::insert`]
    /// caches.
    Leaf,
    /// Evicted only once no [`Self::Leaf`] object is left: the interior
    /// pages of a tree.
    Interior,
}

/// One cached object, with its reported size and its reference bit.
struct CacheEntry {
    value: ArchiveObject,
    bytes: u64,
    referenced: AtomicBool,
}

#[derive(Default)]
struct CacheInner {
    entries: BTreeMap<String, BTreeMap<String, CacheEntry>>,
    /// The leaf tier's clock: its cached keys, oldest first.
    leaves: VecDeque<(String, String)>,
    /// The interior tier's clock, evicted from only when `leaves` is empty.
    interior: VecDeque<(String, String)>,
    cached_bytes: u64,
    cap_bytes: u64,
}

impl CacheInner {
    /// Evicts until `incoming` more bytes fit under the cap: the leaf tier
    /// first, the interior tier only once no leaf is left; within a tier
    /// approximate LRU, by a clock over the entries' reference bits (second
    /// chance). A referenced entry has its bit cleared and moves to the back
    /// of its tier; an unreferenced one leaves. Returns how many entries it
    /// took from the interior tier's clock, each cleared or evicted.
    fn evict_for(&mut self, incoming: u64) -> u64 {
        let mut interior_pops = 0;
        while self.cached_bytes.saturating_add(incoming) > self.cap_bytes {
            let (clock, tier) = if self.leaves.is_empty() {
                (&mut self.interior, ArchiveObjectTier::Interior)
            } else {
                (&mut self.leaves, ArchiveObjectTier::Leaf)
            };
            let Some((namespace, id)) = clock.pop_front() else {
                break;
            };
            if tier == ArchiveObjectTier::Interior {
                interior_pops += 1;
            }
            let Some(objects) = self.entries.get_mut(&namespace) else {
                continue;
            };
            let Some(entry) = objects.get(&id) else {
                continue;
            };
            if entry.referenced.swap(false, Ordering::Relaxed) {
                self.clock_of(tier).push_back((namespace, id));
                continue;
            }
            if let Some(entry) = objects.remove(&id) {
                self.cached_bytes = self.cached_bytes.saturating_sub(entry.bytes);
            }
            if objects.is_empty() {
                self.entries.remove(&namespace);
            }
        }
        interior_pops
    }

    fn clock_of(&mut self, tier: ArchiveObjectTier) -> &mut VecDeque<(String, String)> {
        match tier {
            ArchiveObjectTier::Leaf => &mut self.leaves,
            ArchiveObjectTier::Interior => &mut self.interior,
        }
    }
}

/// A per-store cache of decoded archive objects, keyed by namespace and
/// object id, shared by a run and its forks through their attachment.
///
/// Thread safe: lookups take a shared lock and set the entry's reference
/// bit; inserts take an exclusive one. Eviction takes the leaf tier before
/// the interior tier ([`ArchiveObjectTier`]), each approximate LRU (a clock
/// over the reference bits), and changes nothing but memory; the cache is
/// never hashed or saved.
///
/// **Contract, for every user:** cache only immutable, content-addressed
/// objects, and insert an object only after its id was checked against
/// bytes this attachment's own provider served. A cached object answers for
/// a store that has since lost it. The kernel cannot enforce this
/// discipline; `canwu-resource` keeps it by caching filter pages only.
pub struct ArchiveObjectCache {
    inner: RwLock<CacheInner>,
    /// How many entries eviction has taken from the interior tier's clock;
    /// see [`Self::interior_sweeps`].
    interior_sweeps: AtomicU64,
}

impl ArchiveObjectCache {
    fn new(cap_bytes: u64) -> Self {
        Self {
            inner: RwLock::new(CacheInner {
                cap_bytes,
                ..CacheInner::default()
            }),
            interior_sweeps: AtomicU64::new(0),
        }
    }

    /// How many entries eviction has taken from the interior tier's clock
    /// since the cache was made: each such step either cleared an interior
    /// entry's reference bit or evicted it, and nothing else clears an
    /// interior entry's bit or removes it. So a holder of an interior object
    /// that sees the same count as at its last [`Self::get`] or insert knows
    /// that the object is still cached with its bit as that call left it.
    /// Changes nothing; never hashed or saved.
    #[must_use]
    pub fn interior_sweeps(&self) -> u64 {
        self.interior_sweeps.load(Ordering::Acquire)
    }

    /// Publishes the interior steps of one eviction.
    fn count_interior(&self, pops: u64) {
        if pops > 0 {
            self.interior_sweeps.fetch_add(pops, Ordering::Release);
        }
    }

    /// The cached object `id` of `namespace`, if the cache holds it.
    ///
    /// Only immutable, content-addressed objects are cached, each inserted
    /// after its id was checked against bytes this attachment's own provider
    /// served. A cached object answers for a store that has since lost it;
    /// the kernel cannot enforce this discipline.
    #[must_use]
    pub fn get(&self, namespace: &str, id: &str) -> Option<Arc<dyn Any + Send + Sync>> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let entry = inner.entries.get(namespace)?.get(id)?;
        entry.referenced.store(true, Ordering::Relaxed);
        Some(Arc::clone(&entry.value))
    }

    /// Caches `value` as object `id` of `namespace`, charged `bytes`, its
    /// decoded size as the caller reports it. Entries are evicted first
    /// until it fits under the cap; an object larger than the cap is not
    /// cached, and an object the cache already holds is kept as it is.
    /// After any insert, [`Self::cached_bytes`] is at most
    /// [`Self::cap_bytes`].
    ///
    /// Insert only immutable, content-addressed objects, and only after the
    /// object's id was checked against bytes this attachment's own provider
    /// served: a cached object answers for a store that has since lost it.
    /// The kernel cannot enforce this; `canwu-resource` caches filter pages
    /// only.
    ///
    /// The object goes in the [`ArchiveObjectTier::Leaf`] tier; see
    /// [`Self::insert_in_tier`].
    pub fn insert(&self, namespace: &str, id: &str, value: Arc<dyn Any + Send + Sync>, bytes: u64) {
        self.insert_in_tier(namespace, id, value, bytes, ArchiveObjectTier::Leaf);
    }

    /// [`Self::insert`] into `tier`: interior pages of a tree go in
    /// [`ArchiveObjectTier::Interior`], evicted only once no leaf is left.
    /// An object the cache already holds keeps its tier.
    pub fn insert_in_tier(
        &self,
        namespace: &str,
        id: &str,
        value: Arc<dyn Any + Send + Sync>,
        bytes: u64,
        tier: ArchiveObjectTier,
    ) {
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if bytes > inner.cap_bytes {
            return;
        }
        if inner
            .entries
            .get(namespace)
            .is_some_and(|objects| objects.contains_key(id))
        {
            return;
        }
        let pops = inner.evict_for(bytes);
        self.count_interior(pops);
        inner
            .entries
            .entry(namespace.to_owned())
            .or_default()
            .insert(
                id.to_owned(),
                CacheEntry {
                    value,
                    bytes,
                    referenced: AtomicBool::new(false),
                },
            );
        inner
            .clock_of(tier)
            .push_back((namespace.to_owned(), id.to_owned()));
        inner.cached_bytes = inner.cached_bytes.saturating_add(bytes);
    }

    /// The cap on the decoded bytes this cache holds.
    #[must_use]
    pub fn cap_bytes(&self) -> u64 {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .cap_bytes
    }

    /// The decoded bytes the cache holds now, as their inserters reported
    /// them.
    #[must_use]
    pub fn cached_bytes(&self) -> u64 {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .cached_bytes
    }

    /// How many objects the cache holds.
    #[must_use]
    pub fn len(&self) -> usize {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        inner.leaves.len() + inner.interior.len()
    }

    /// Whether the cache holds no object.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sets the cap, evicting down to it when it is lowered.
    fn set_cap_bytes(&self, cap: u64) {
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        inner.cap_bytes = cap;
        let pops = inner.evict_for(0);
        self.count_interior(pops);
    }
}

impl std::fmt::Debug for ArchiveObjectCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        formatter
            .debug_struct("ArchiveObjectCache")
            .field("len", &(inner.leaves.len() + inner.interior.len()))
            .field("cached_bytes", &inner.cached_bytes)
            .field("cap_bytes", &inner.cap_bytes)
            .field("interior_sweeps", &self.interior_sweeps())
            .finish()
    }
}

/// Objects kept for one scope only: one per boundary, per host admission or
/// command call, and per detached view; never shared between scopes and
/// dropped at the scope's end. Keyed like [`ArchiveObjectCache`], by
/// namespace and the id of the object it holds.
///
/// `canwu-resource` keeps in it, per filter root, a tree of that root and the
/// interior filter pages the scope's walks visited (0.33.0, W1); per head
/// directory, the directory and the lookup pages the scope's lookups read
/// (G-142 Step 3); and one byte budget bounding both. So each scope reads
/// each root and directory it looks up exactly once, and every page it holds
/// at most once.
#[derive(Default)]
pub struct ArchiveScopeSlot {
    objects: Mutex<BTreeMap<String, BTreeMap<String, ArchiveObject>>>,
}

impl ArchiveScopeSlot {
    /// The object `id` of `namespace` this scope keeps, if any.
    #[must_use]
    pub fn get(&self, namespace: &str, id: &str) -> Option<Arc<dyn Any + Send + Sync>> {
        self.objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(namespace)?
            .get(id)
            .cloned()
    }

    /// Keeps `value` as object `id` of `namespace` for the rest of this
    /// scope, replacing any object it kept under that key.
    pub fn insert(&self, namespace: &str, id: &str, value: Arc<dyn Any + Send + Sync>) {
        self.objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(namespace.to_owned())
            .or_default()
            .insert(id.to_owned(), value);
    }
}

impl std::fmt::Debug for ArchiveScopeSlot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let objects = self.objects.lock().unwrap_or_else(PoisonError::into_inner);
        formatter
            .debug_struct("ArchiveScopeSlot")
            .field("namespaces", &objects.len())
            .finish()
    }
}

/// A host's handle on a run's attachment: its cache and its own provider,
/// so a host prefill reads only the run's own store. `Clone + Send + Sync`.
#[derive(Clone, Debug)]
pub struct ArchiveObjectCacheHandle {
    attachment: Arc<ArchiveAttachment>,
}

impl ArchiveObjectCacheHandle {
    pub(super) const fn new(attachment: Arc<ArchiveAttachment>) -> Self {
        Self { attachment }
    }

    /// The attachment's cache; see [`ArchiveObjectCache`] for its contract.
    #[must_use]
    pub fn cache(&self) -> &ArchiveObjectCache {
        &self.attachment.cache
    }

    /// Loads one archive object through the attachment's own provider,
    /// never the cache.
    pub fn load_object(&self, namespace: &str, id: &str) -> Result<Option<Vec<u8>>, CanwuError> {
        self.attachment
            .provider
            .load_plugin_archive_object(namespace, id)
    }
}
