//! Engine-internal persistent collections: the one place Canwu names the
//! crate that stores its shared runtime state.
//!
//! **Engine-internal, with no stability promise.** Only Canwu's own crates
//! may use this module; its items can change or vanish in any release. It is
//! hidden from the documentation and not re-exported by `canwu-api`.
//!
//! The engine copies its whole live state for every command, ingress,
//! scheduled batch, boundary, decision mutation, fork and save, so it keeps
//! that state in persistent collections: a clone is O(1) and shares every
//! entry with the original, and a later write copies only the path it
//! touches. Every first-party crate reaches such a collection through this
//! module only, so the storage backend is a one-module choice. The backend is
//! `imbl` 7.0.2 (`im` 15 before it); no `imbl` type appears in any
//! signature or trait bound here. The module exists only with this crate's
//! `collections` feature, which is what pulls `imbl` in.
//!
//! # Invariants
//!
//! - **Forward only.** No iterator of this module implements
//!   [`DoubleEndedIterator`], and no map or set offers a predecessor lookup
//!   (`get_prev`). `im` 15.1, the earlier backend, dropped elements when one
//!   of its ordered trees was iterated in reverse once it was three levels
//!   deep (from about 2,177 entries), so the types enforce what was a rule:
//!   key a collection in the order you need (for example by
//!   [`std::cmp::Reverse`]) and walk it forward. Add a reverse iterator or
//!   reverse range here only with a reverse case for it in the seam's
//!   differential test (`tests/persistent_collections.rs`), and delete its
//!   `assert_forward_only!` line below. The backend probe
//!   (`src/collections_reverse_probe.rs`) shows that `imbl` 7.0.2 itself
//!   walks backwards correctly at 2,200 to 20,000 entries.
//!   [`PersistentOrdMap::get_min`], [`PersistentOrdMap::get_max`], their set
//!   counterparts and forward ranges, bounded or not, are safe.
//! - **O(1) clone with sharing.** [`Clone`] never copies entries; `ptr_eq`
//!   tells whether two values still share their root.
//! - **Deterministic order.** The ordered map, set and list iterate in key or
//!   index order, the same order a [`std::collections::BTreeMap`],
//!   [`std::collections::BTreeSet`] or [`Vec`] of the same content would.
//! - **Hash variants never reach bytes.** [`PersistentHashMap`] and
//!   [`PersistentHashSet`] use a per-process random hasher, so their
//!   iteration order differs between runs. Read them by key, or sort or count
//!   what you iterate before it reaches a hash, a snapshot or a decision.
//! - **Serde only where the wire needs it.** Only [`PersistentList`] is
//!   [`Serialize`]/[`Deserialize`]: a plain sequence in index order, the same
//!   bytes a [`Vec`] of the same content gives. The other types have no serde
//!   form; persistence walks them forward into std collections.
//!
//! No supported public signature names this module's types.

use serde::de::{Deserialize, Deserializer};
use serde::ser::{Serialize, SerializeSeq as _, Serializer};
use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Index, RangeBounds};

/// A persistent ordered map: O(1) clone with structural sharing, forward
/// iteration in key order. See the [module documentation](self).
pub struct PersistentOrdMap<K, V>(imbl::OrdMap<K, V>);

/// A persistent ordered set: O(1) clone with structural sharing, forward
/// iteration in element order. See the [module documentation](self).
pub struct PersistentOrdSet<A>(imbl::OrdSet<A>);

/// A persistent list (an indexed sequence): O(1) clone with structural
/// sharing, cheap appends at the back and removals at the front. See the
/// [module documentation](self).
pub struct PersistentList<A>(imbl::Vector<A>);

/// A persistent keyed hash map: O(1) clone with structural sharing. Its
/// iteration order is random per process and must never reach bytes; see
/// the [module documentation](self).
pub struct PersistentHashMap<K, V>(imbl::HashMap<K, V>);

/// A persistent keyed hash set: O(1) clone with structural sharing. Its
/// iteration order is random per process and must never reach bytes; see
/// the [module documentation](self).
pub struct PersistentHashSet<A>(imbl::HashSet<A>);

// ---------------------------------------------------------------------------
// Ordered map
// ---------------------------------------------------------------------------

impl<K, V> PersistentOrdMap<K, V> {
    /// An empty map.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self(imbl::OrdMap::new())
    }

    /// Whether the map has no entries.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of entries.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `self` and `other` share the same root, that is, one is an
    /// unmodified clone of the other. Equal content does not imply sharing.
    /// Two empty collections that never held an entry, or that were
    /// cleared, compare as shared even when built apart; one emptied by
    /// removing its entries does not. So a test of sharing needs at least
    /// one entry.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl<K: Ord, V> PersistentOrdMap<K, V> {
    /// The value under `key`.
    #[inline]
    #[must_use]
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.get(key)
    }

    /// The stored key and value under `key`.
    #[inline]
    #[must_use]
    pub fn get_key_value<Q>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.get_key_value(key)
    }

    /// Whether the map has an entry under `key`.
    #[inline]
    #[must_use]
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.contains_key(key)
    }

    /// The entry with the smallest key.
    #[inline]
    #[must_use]
    pub fn get_min(&self) -> Option<(&K, &V)> {
        self.0.get_min().map(|(key, value)| (key, value))
    }

    /// The entry with the largest key.
    #[inline]
    #[must_use]
    pub fn get_max(&self) -> Option<(&K, &V)> {
        self.0.get_max().map(|(key, value)| (key, value))
    }

    /// Every entry in ascending key order. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn iter(&self) -> ord_map::Iter<'_, K, V> {
        ord_map::Iter {
            inner: self.0.iter(),
        }
    }

    /// Every key in ascending order. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn keys(&self) -> ord_map::Keys<'_, K, V> {
        ord_map::Keys {
            inner: self.0.keys(),
        }
    }

    /// Every value in ascending key order. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn values(&self) -> ord_map::Values<'_, K, V> {
        ord_map::Values {
            inner: self.0.values(),
        }
    }

    /// The entries whose keys fall in `range`, in ascending key order.
    /// Forward only: a range is a forward seek from its lower bound.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn range<R, Q>(&self, range: R) -> ord_map::Range<'_, K, V>
    where
        R: RangeBounds<Q>,
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        ord_map::Range {
            inner: self.0.range(range),
        }
    }
}

impl<K: Ord + Clone, V: Clone> PersistentOrdMap<K, V> {
    /// A map of one entry.
    #[inline]
    #[must_use]
    pub fn unit(key: K, value: V) -> Self {
        Self(imbl::OrdMap::unit(key, value))
    }

    /// A mutable reference to the value under `key`, copying the shared path
    /// to it first.
    #[inline]
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.get_mut(key)
    }

    /// Inserts `value` under `key`, returning the value it replaced.
    #[inline]
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.0.insert(key, value)
    }

    /// Removes the entry under `key`, returning its value.
    #[inline]
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.remove(key)
    }

    /// The entry under `key`, for in-place insertion or update.
    #[inline]
    pub fn entry(&mut self, key: K) -> ord_map::Entry<'_, K, V> {
        ord_map::Entry {
            inner: self.0.entry(key),
        }
    }

    /// Removes every entry.
    #[inline]
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl<K, V> Clone for PersistentOrdMap<K, V> {
    /// O(1): the clone shares every entry with `self`.
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K, V> Default for PersistentOrdMap<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> fmt::Debug for PersistentOrdMap<K, V>
where
    K: Ord + fmt::Debug,
    V: fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<K, V> PartialEq for PersistentOrdMap<K, V>
where
    K: Ord + PartialEq,
    V: PartialEq,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<K, V> Eq for PersistentOrdMap<K, V>
where
    K: Ord + Eq,
    V: Eq,
{
}

impl<K, V> PartialOrd for PersistentOrdMap<K, V>
where
    K: Ord,
    V: PartialOrd,
{
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl<K, V> Ord for PersistentOrdMap<K, V>
where
    K: Ord,
    V: Ord,
{
    #[inline]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<K, V> Hash for PersistentOrdMap<K, V>
where
    K: Ord + Hash,
    V: Hash,
{
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl<K, V, Q> Index<&Q> for PersistentOrdMap<K, V>
where
    K: Ord + Borrow<Q>,
    Q: Ord + ?Sized,
{
    type Output = V;

    /// # Panics
    ///
    /// Panics when the map has no entry under `key`.
    #[inline]
    fn index(&self, key: &Q) -> &V {
        self.get(key)
            .expect("persistent ordered map has no entry under the key")
    }
}

/// Collects entries, converting each key and value with [`From`] (so an
/// `Arc<V>` map collects plain `V`s).
impl<K, V, RK, RV> FromIterator<(RK, RV)> for PersistentOrdMap<K, V>
where
    K: Ord + Clone + From<RK>,
    V: Clone + From<RV>,
{
    #[inline]
    fn from_iter<I: IntoIterator<Item = (RK, RV)>>(entries: I) -> Self {
        Self(entries.into_iter().collect())
    }
}

/// Inserts entries in order, converting each key and value with [`From`];
/// a later entry replaces an earlier one under the same key.
impl<K, V, RK, RV> Extend<(RK, RV)> for PersistentOrdMap<K, V>
where
    K: Ord + Clone + From<RK>,
    V: Clone + From<RV>,
{
    #[inline]
    fn extend<I: IntoIterator<Item = (RK, RV)>>(&mut self, entries: I) {
        self.0.extend(entries);
    }
}

impl<K: Ord + Clone, V: Clone> From<std::collections::BTreeMap<K, V>> for PersistentOrdMap<K, V> {
    #[inline]
    fn from(entries: std::collections::BTreeMap<K, V>) -> Self {
        entries.into_iter().collect()
    }
}

impl<'a, K: Ord, V> IntoIterator for &'a PersistentOrdMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = ord_map::Iter<'a, K, V>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<K: Ord + Clone, V: Clone> IntoIterator for PersistentOrdMap<K, V> {
    type Item = (K, V);
    type IntoIter = ord_map::IntoIter<K, V>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        ord_map::IntoIter {
            inner: self.0.into_iter(),
        }
    }
}

/// Forward-only iterators and the entry type of [`PersistentOrdMap`].
pub mod ord_map {
    use imbl::shared_ptr::DefaultSharedPtr as Ptr;

    /// Every entry of a [`super::PersistentOrdMap`] in ascending key order.
    /// Forward only.
    pub struct Iter<'a, K, V> {
        pub(super) inner: imbl::ordmap::Iter<'a, K, V, Ptr>,
    }

    impl<'a, K: Ord + 'a, V: 'a> Iterator for Iter<'a, K, V> {
        type Item = (&'a K, &'a V);

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, K: Ord + 'a, V: 'a> ExactSizeIterator for Iter<'a, K, V> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// Every key of a [`super::PersistentOrdMap`] in ascending order.
    /// Forward only.
    pub struct Keys<'a, K, V> {
        pub(super) inner: imbl::ordmap::Keys<'a, K, V, Ptr>,
    }

    impl<'a, K: Ord + 'a, V: 'a> Iterator for Keys<'a, K, V> {
        type Item = &'a K;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, K: Ord + 'a, V: 'a> ExactSizeIterator for Keys<'a, K, V> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// Every value of a [`super::PersistentOrdMap`] in ascending key order.
    /// Forward only.
    pub struct Values<'a, K, V> {
        pub(super) inner: imbl::ordmap::Values<'a, K, V, Ptr>,
    }

    impl<'a, K: Ord + 'a, V: 'a> Iterator for Values<'a, K, V> {
        type Item = &'a V;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, K: Ord + 'a, V: 'a> ExactSizeIterator for Values<'a, K, V> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// The entries of a [`super::PersistentOrdMap`] within a key range, in
    /// ascending key order. Forward only; its length is not known up front.
    pub struct Range<'a, K, V> {
        pub(super) inner: imbl::ordmap::RangedIter<'a, K, V, Ptr>,
    }

    impl<'a, K: Ord + 'a, V: 'a> Iterator for Range<'a, K, V> {
        type Item = (&'a K, &'a V);

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            (0, self.inner.size_hint().1)
        }
    }

    /// Every entry of a consumed [`super::PersistentOrdMap`] in ascending key
    /// order. Forward only.
    pub struct IntoIter<K, V> {
        pub(super) inner: imbl::ordmap::ConsumingIter<K, V, Ptr>,
    }

    impl<K: Ord + Clone, V: Clone> Iterator for IntoIter<K, V> {
        type Item = (K, V);

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    /// One entry of a [`super::PersistentOrdMap`], present or absent, from
    /// [`super::PersistentOrdMap::entry`].
    pub struct Entry<'a, K: Ord + Clone, V: Clone> {
        pub(super) inner: imbl::ordmap::Entry<'a, K, V, Ptr>,
    }

    impl<'a, K: Ord + Clone + 'a, V: Clone + 'a> Entry<'a, K, V> {
        /// The entry's key.
        #[inline]
        #[must_use]
        pub fn key(&self) -> &K {
            self.inner.key()
        }

        /// The value, inserting `default` first if the entry is absent.
        #[inline]
        pub fn or_insert(self, default: V) -> &'a mut V {
            self.inner.or_insert(default)
        }

        /// The value, inserting `default()` first if the entry is absent.
        #[inline]
        pub fn or_insert_with<F: FnOnce() -> V>(self, default: F) -> &'a mut V {
            self.inner.or_insert_with(default)
        }

        /// The value, inserting `V::default()` first if the entry is absent.
        #[inline]
        pub fn or_default(self) -> &'a mut V
        where
            V: Default,
        {
            self.inner.or_default()
        }

        /// Applies `update` to the value if the entry is present.
        #[inline]
        #[must_use]
        pub fn and_modify<F: FnOnce(&mut V)>(self, update: F) -> Self {
            Self {
                inner: self.inner.and_modify(update),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Ordered set
// ---------------------------------------------------------------------------

impl<A> PersistentOrdSet<A> {
    /// An empty set.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self(imbl::OrdSet::new())
    }

    /// Whether the set has no elements.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of elements.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `self` and `other` share the same root, that is, one is an
    /// unmodified clone of the other. Equal content does not imply sharing.
    /// Two empty collections that never held an entry, or that were
    /// cleared, compare as shared even when built apart; one emptied by
    /// removing its entries does not. So a test of sharing needs at least
    /// one entry.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl<A: Ord> PersistentOrdSet<A> {
    /// Whether the set holds `value`.
    #[inline]
    #[must_use]
    pub fn contains<Q>(&self, value: &Q) -> bool
    where
        A: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.contains(value)
    }

    /// The smallest element.
    #[inline]
    #[must_use]
    pub fn get_min(&self) -> Option<&A> {
        self.0.get_min()
    }

    /// The largest element.
    #[inline]
    #[must_use]
    pub fn get_max(&self) -> Option<&A> {
        self.0.get_max()
    }

    /// Every element in ascending order. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn iter(&self) -> ord_set::Iter<'_, A> {
        ord_set::Iter {
            inner: self.0.iter(),
        }
    }

    /// The elements that fall in `range`, in ascending order. Forward only:
    /// a range is a forward seek from its lower bound.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn range<R, Q>(&self, range: R) -> ord_set::Range<'_, A>
    where
        R: RangeBounds<Q>,
        A: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        ord_set::Range {
            inner: self.0.range(range),
        }
    }
}

impl<A: Ord + Clone> PersistentOrdSet<A> {
    /// A set of one element.
    #[inline]
    #[must_use]
    pub fn unit(value: A) -> Self {
        Self(imbl::OrdSet::unit(value))
    }

    /// Inserts `value`, returning the equal element it replaced.
    #[inline]
    pub fn insert(&mut self, value: A) -> Option<A> {
        self.0.insert(value)
    }

    /// Removes `value`, returning the removed element.
    #[inline]
    pub fn remove<Q>(&mut self, value: &Q) -> Option<A>
    where
        A: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.0.remove(value)
    }

    /// Removes and returns the smallest element.
    #[inline]
    pub fn remove_min(&mut self) -> Option<A> {
        self.0.remove_min()
    }

    /// Removes every element.
    #[inline]
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl<A> Clone for PersistentOrdSet<A> {
    /// O(1): the clone shares every element with `self`.
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A> Default for PersistentOrdSet<A> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<A> fmt::Debug for PersistentOrdSet<A>
where
    A: Ord + fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<A> PartialEq for PersistentOrdSet<A>
where
    A: Ord,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<A> Eq for PersistentOrdSet<A> where A: Ord + Eq {}

impl<A> PartialOrd for PersistentOrdSet<A>
where
    A: Ord,
{
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<A> Ord for PersistentOrdSet<A>
where
    A: Ord,
{
    #[inline]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<A> Hash for PersistentOrdSet<A>
where
    A: Ord + Hash,
{
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// Collects elements, converting each with [`From`].
impl<A, R> FromIterator<R> for PersistentOrdSet<A>
where
    A: Ord + Clone + From<R>,
{
    #[inline]
    fn from_iter<I: IntoIterator<Item = R>>(values: I) -> Self {
        Self(values.into_iter().collect())
    }
}

/// Inserts elements in order, converting each with [`From`].
impl<A, R> Extend<R> for PersistentOrdSet<A>
where
    A: Ord + Clone + From<R>,
{
    #[inline]
    fn extend<I: IntoIterator<Item = R>>(&mut self, values: I) {
        self.0.extend(values);
    }
}

impl<'a, A: Ord> IntoIterator for &'a PersistentOrdSet<A> {
    type Item = &'a A;
    type IntoIter = ord_set::Iter<'a, A>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<A: Ord + Clone> IntoIterator for PersistentOrdSet<A> {
    type Item = A;
    type IntoIter = ord_set::IntoIter<A>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        ord_set::IntoIter {
            inner: self.0.into_iter(),
        }
    }
}

/// Forward-only iterators of [`PersistentOrdSet`].
pub mod ord_set {
    use imbl::shared_ptr::DefaultSharedPtr as Ptr;

    /// Every element of a [`super::PersistentOrdSet`] in ascending order.
    /// Forward only.
    pub struct Iter<'a, A> {
        pub(super) inner: imbl::ordset::Iter<'a, A, Ptr>,
    }

    impl<'a, A: Ord + 'a> Iterator for Iter<'a, A> {
        type Item = &'a A;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, A: Ord + 'a> ExactSizeIterator for Iter<'a, A> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// The elements of a [`super::PersistentOrdSet`] within a range, in
    /// ascending order. Forward only; its length is not known up front.
    pub struct Range<'a, A> {
        pub(super) inner: imbl::ordset::RangedIter<'a, A, Ptr>,
    }

    impl<'a, A: Ord + 'a> Iterator for Range<'a, A> {
        type Item = &'a A;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            (0, self.inner.size_hint().1)
        }
    }

    /// Every element of a consumed [`super::PersistentOrdSet`] in ascending
    /// order. Forward only.
    pub struct IntoIter<A> {
        pub(super) inner: imbl::ordset::ConsumingIter<A, Ptr>,
    }

    impl<A: Ord + Clone> Iterator for IntoIter<A> {
        type Item = A;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }
}

// ---------------------------------------------------------------------------
// List
// ---------------------------------------------------------------------------

impl<A: Clone> PersistentList<A> {
    /// An empty list.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self(imbl::Vector::new())
    }

    /// A list of one element.
    #[inline]
    #[must_use]
    pub fn unit(value: A) -> Self {
        Self(imbl::Vector::unit(value))
    }

    /// Whether the list has no elements.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of elements.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `self` and `other` share the same root. True for an
    /// unmodified clone of a list that has grown past a few elements. A list
    /// held inline (one that never grew past a few elements, or that `clear`
    /// or a `retain` rebuild left that small) never reports sharing, even
    /// with its own clone, and two empty lists may report sharing whatever
    /// their history. Equal content does not imply sharing.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }

    /// The element at `index`.
    #[inline]
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&A> {
        self.0.get(index)
    }

    /// The first element.
    #[inline]
    #[must_use]
    pub fn front(&self) -> Option<&A> {
        self.0.front()
    }

    /// The last element.
    #[inline]
    #[must_use]
    pub fn back(&self) -> Option<&A> {
        self.0.back()
    }

    /// Every element in index order. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn iter(&self) -> list::Iter<'_, A> {
        list::Iter {
            inner: self.0.iter(),
        }
    }

    /// Appends `value` at the back.
    #[inline]
    pub fn push_back(&mut self, value: A) {
        self.0.push_back(value);
    }

    /// Removes and returns the first element.
    #[inline]
    pub fn pop_front(&mut self) -> Option<A> {
        self.0.pop_front()
    }

    /// Replaces the element at `index`, returning the one it replaced.
    ///
    /// # Panics
    ///
    /// Panics when `index` is out of bounds.
    #[inline]
    pub fn set(&mut self, index: usize, value: A) -> A {
        self.0.set(index, value)
    }

    /// Inserts `value` at `index`, shifting the later elements back.
    ///
    /// # Panics
    ///
    /// Panics when `index` is greater than the length.
    #[inline]
    pub fn insert(&mut self, index: usize, value: A) {
        self.0.insert(index, value);
    }

    /// Removes every element.
    #[inline]
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Keeps only the elements for which `keep` returns `true`, in order.
    /// `keep` is called once for each element, front to back.
    ///
    /// When every element is kept the list is left untouched, so it still
    /// shares its root with any clone. Otherwise the kept elements are
    /// cloned into a new list.
    pub fn retain<F: FnMut(&A) -> bool>(&mut self, mut keep: F) {
        // Not `imbl::Vector::retain`. In `imbl` 7.0.2 it moves elements with
        // `FocusMut::swap`, which reaches `Chunk::as_mut_slice_ptr` of
        // `imbl-sized-chunks` 0.2.0; that slice starts at the chunk's first
        // slot and ignores its front offset. So on a vector in tree form
        // with a chunk whose front was popped (`pop_front`, `push_front`)
        // it keeps the right number of elements but the wrong ones, and for
        // a type that is not `Copy` it reads moved-out slots. Found by the
        // 0.29.0 release tests; `im` 15.1.0 was right. `Vector::sort`,
        // `sort_by` and `focus_mut` take the same path: never forward them
        // through this seam. Rebuild from a forward pass instead.
        let mut values = self.0.iter();
        let mut first_dropped = 0;
        loop {
            match values.next() {
                None => return,
                Some(value) if keep(value) => first_dropped += 1,
                Some(_) => break,
            }
        }
        let mut kept: imbl::Vector<A> = self.0.iter().take(first_dropped).cloned().collect();
        for value in values {
            if keep(value) {
                kept.push_back(value.clone());
            }
        }
        self.0 = kept;
    }

    /// Binary search of a list sorted by `compare`, as
    /// [`slice::binary_search_by`].
    ///
    /// # Errors
    ///
    /// Returns the index where a matching element could be inserted when no
    /// element matches.
    #[inline]
    pub fn binary_search_by<F>(&self, compare: F) -> Result<usize, usize>
    where
        F: FnMut(&A) -> std::cmp::Ordering,
    {
        self.0.binary_search_by(compare)
    }
}

impl<A> Clone for PersistentList<A>
where
    A: Clone,
{
    /// O(1): the clone shares every element with `self`.
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A: Clone> Default for PersistentList<A> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<A> fmt::Debug for PersistentList<A>
where
    A: Clone + fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<A> PartialEq for PersistentList<A>
where
    A: Clone + PartialEq,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<A> Eq for PersistentList<A> where A: Clone + Eq {}

impl<A> PartialOrd for PersistentList<A>
where
    A: Clone + PartialOrd,
{
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl<A> Ord for PersistentList<A>
where
    A: Clone + Ord,
{
    #[inline]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<A> Hash for PersistentList<A>
where
    A: Clone + Hash,
{
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl<A: Clone> Index<usize> for PersistentList<A> {
    type Output = A;

    /// # Panics
    ///
    /// Panics when `index` is out of bounds.
    #[inline]
    fn index(&self, index: usize) -> &A {
        &self.0[index]
    }
}

impl<A: Clone> From<Vec<A>> for PersistentList<A> {
    #[inline]
    fn from(values: Vec<A>) -> Self {
        Self(imbl::Vector::from(values))
    }
}

impl<A: Clone> FromIterator<A> for PersistentList<A> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = A>>(values: I) -> Self {
        Self(values.into_iter().collect())
    }
}

impl<A: Clone> Extend<A> for PersistentList<A> {
    #[inline]
    fn extend<I: IntoIterator<Item = A>>(&mut self, values: I) {
        self.0.extend(values);
    }
}

impl<'a, A: Clone> IntoIterator for &'a PersistentList<A> {
    type Item = &'a A;
    type IntoIter = list::Iter<'a, A>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A plain sequence in index order: the same bytes as a [`Vec`] of the same
/// elements (and as `im`'s own encoding, which wrote the length hint and
/// then each element).
impl<A: Clone + Serialize> Serialize for PersistentList<A> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for value in self {
            sequence.serialize_element(value)?;
        }
        sequence.end()
    }
}

/// Accepts exactly what a [`Vec`] of the same elements accepts.
impl<'de, A: Clone + Deserialize<'de>> Deserialize<'de> for PersistentList<A> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<A>::deserialize(deserializer).map(Self::from)
    }
}

/// The forward-only iterator of [`PersistentList`].
pub mod list {
    use imbl::shared_ptr::DefaultSharedPtr as Ptr;

    /// Every element of a [`super::PersistentList`] in index order. Forward
    /// only.
    pub struct Iter<'a, A> {
        pub(super) inner: imbl::vector::Iter<'a, A, Ptr>,
    }

    impl<'a, A: Clone + 'a> Iterator for Iter<'a, A> {
        type Item = &'a A;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, A: Clone + 'a> ExactSizeIterator for Iter<'a, A> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }
}

// ---------------------------------------------------------------------------
// Hash map and set
// ---------------------------------------------------------------------------

impl<K, V> PersistentHashMap<K, V> {
    /// An empty map.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self(imbl::HashMap::new())
    }

    /// Whether the map has no entries.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of entries.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `self` and `other` share the same root, that is, one is an
    /// unmodified clone of the other. Equal content does not imply sharing.
    /// Two empty collections that never held an entry, or that were
    /// cleared, compare as shared even when built apart; one emptied by
    /// removing its entries does not. So a test of sharing needs at least
    /// one entry.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }

    /// Every entry, in an order that is random per process: never let it
    /// reach bytes. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn iter(&self) -> hash_map::Iter<'_, K, V> {
        hash_map::Iter {
            inner: self.0.iter(),
        }
    }

    /// Every key, in an order that is random per process: never let it
    /// reach bytes. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn keys(&self) -> hash_map::Keys<'_, K, V> {
        hash_map::Keys {
            inner: self.0.keys(),
        }
    }

    /// Every value, in an order that is random per process: never let it
    /// reach bytes. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn values(&self) -> hash_map::Values<'_, K, V> {
        hash_map::Values {
            inner: self.0.values(),
        }
    }
}

impl<K: Hash + Eq, V> PersistentHashMap<K, V> {
    /// The value under `key`.
    #[inline]
    #[must_use]
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.get(key)
    }

    /// The stored key and value under `key`.
    #[inline]
    #[must_use]
    pub fn get_key_value<Q>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.get_key_value(key)
    }

    /// Whether the map has an entry under `key`.
    #[inline]
    #[must_use]
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.contains_key(key)
    }
}

impl<K: Hash + Eq + Clone, V: Clone> PersistentHashMap<K, V> {
    /// A mutable reference to the value under `key`, copying the shared path
    /// to it first.
    #[inline]
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.get_mut(key)
    }

    /// Inserts `value` under `key`, returning the value it replaced.
    #[inline]
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.0.insert(key, value)
    }

    /// Removes the entry under `key`, returning its value.
    #[inline]
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.remove(key)
    }

    /// The entry under `key`, for in-place insertion or update.
    #[inline]
    pub fn entry(&mut self, key: K) -> hash_map::Entry<'_, K, V> {
        hash_map::Entry {
            inner: self.0.entry(key),
        }
    }
}

impl<K, V> Clone for PersistentHashMap<K, V>
where
    K: Clone,
    V: Clone,
{
    /// O(1): the clone shares every entry with `self`.
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K, V> Default for PersistentHashMap<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> fmt::Debug for PersistentHashMap<K, V>
where
    K: Hash + Eq + fmt::Debug,
    V: fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<K, V> PartialEq for PersistentHashMap<K, V>
where
    K: Hash + Eq,
    V: PartialEq,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<K, V> Eq for PersistentHashMap<K, V>
where
    K: Hash + Eq,
    V: Eq,
{
}

impl<K: Hash + Eq + Clone, V: Clone> FromIterator<(K, V)> for PersistentHashMap<K, V> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        Self(entries.into_iter().collect())
    }
}

impl<'a, K, V> IntoIterator for &'a PersistentHashMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = hash_map::Iter<'a, K, V>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterators and the entry type of [`PersistentHashMap`]. Their order is
/// random per process.
pub mod hash_map {
    use imbl::shared_ptr::DefaultSharedPtr as Ptr;

    /// Every entry of a [`super::PersistentHashMap`], in an order that is
    /// random per process.
    pub struct Iter<'a, K, V> {
        pub(super) inner: imbl::hashmap::Iter<'a, K, V, Ptr>,
    }

    impl<'a, K: 'a, V: 'a> Iterator for Iter<'a, K, V> {
        type Item = (&'a K, &'a V);

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, K: 'a, V: 'a> ExactSizeIterator for Iter<'a, K, V> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// Every key of a [`super::PersistentHashMap`], in an order that is
    /// random per process.
    pub struct Keys<'a, K, V> {
        pub(super) inner: imbl::hashmap::Keys<'a, K, V, Ptr>,
    }

    impl<'a, K: 'a, V: 'a> Iterator for Keys<'a, K, V> {
        type Item = &'a K;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, K: 'a, V: 'a> ExactSizeIterator for Keys<'a, K, V> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// Every value of a [`super::PersistentHashMap`], in an order that is
    /// random per process.
    pub struct Values<'a, K, V> {
        pub(super) inner: imbl::hashmap::Values<'a, K, V, Ptr>,
    }

    impl<'a, K: 'a, V: 'a> Iterator for Values<'a, K, V> {
        type Item = &'a V;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, K: 'a, V: 'a> ExactSizeIterator for Values<'a, K, V> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// One entry of a [`super::PersistentHashMap`], present or absent, from
    /// [`super::PersistentHashMap::entry`].
    pub struct Entry<'a, K: std::hash::Hash + Eq + Clone, V: Clone> {
        pub(super) inner:
            imbl::hashmap::Entry<'a, K, V, std::collections::hash_map::RandomState, Ptr>,
    }

    impl<'a, K: std::hash::Hash + Eq + Clone + 'a, V: Clone + 'a> Entry<'a, K, V> {
        /// The entry's key.
        #[inline]
        #[must_use]
        pub fn key(&self) -> &K {
            self.inner.key()
        }

        /// The value, inserting `default` first if the entry is absent.
        #[inline]
        pub fn or_insert(self, default: V) -> &'a mut V {
            self.inner.or_insert(default)
        }

        /// The value, inserting `default()` first if the entry is absent.
        #[inline]
        pub fn or_insert_with<F: FnOnce() -> V>(self, default: F) -> &'a mut V {
            self.inner.or_insert_with(default)
        }

        /// The value, inserting `V::default()` first if the entry is absent.
        #[inline]
        pub fn or_default(self) -> &'a mut V
        where
            V: Default,
        {
            self.inner.or_default()
        }
    }
}

impl<A> PersistentHashSet<A> {
    /// An empty set.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self(imbl::HashSet::new())
    }

    /// Whether the set has no elements.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of elements.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `self` and `other` share the same root, that is, one is an
    /// unmodified clone of the other. Equal content does not imply sharing.
    /// Two empty collections that never held an entry, or that were
    /// cleared, compare as shared even when built apart; one emptied by
    /// removing its entries does not. So a test of sharing needs at least
    /// one entry.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }

    /// Every element, in an order that is random per process: never let it
    /// reach bytes. Forward only.
    #[inline]
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub fn iter(&self) -> hash_set::Iter<'_, A> {
        hash_set::Iter {
            inner: self.0.iter(),
        }
    }
}

impl<A: Hash + Eq> PersistentHashSet<A> {
    /// Whether the set holds `value`.
    #[inline]
    #[must_use]
    pub fn contains<Q>(&self, value: &Q) -> bool
    where
        A: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.contains(value)
    }
}

impl<A: Hash + Eq + Clone> PersistentHashSet<A> {
    /// A set of one element.
    #[inline]
    #[must_use]
    pub fn unit(value: A) -> Self {
        Self(imbl::HashSet::unit(value))
    }

    /// Inserts `value`, returning the equal element it replaced.
    #[inline]
    pub fn insert(&mut self, value: A) -> Option<A> {
        self.0.insert(value)
    }

    /// Removes `value`, returning the removed element.
    #[inline]
    pub fn remove<Q>(&mut self, value: &Q) -> Option<A>
    where
        A: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.remove(value)
    }
}

impl<A> Clone for PersistentHashSet<A>
where
    A: Clone,
{
    /// O(1): the clone shares every element with `self`.
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A> Default for PersistentHashSet<A> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<A> fmt::Debug for PersistentHashSet<A>
where
    A: Hash + Eq + fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<A> PartialEq for PersistentHashSet<A>
where
    A: Hash + Eq,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<A> Eq for PersistentHashSet<A> where A: Hash + Eq {}

impl<A: Hash + Eq + Clone> FromIterator<A> for PersistentHashSet<A> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = A>>(values: I) -> Self {
        Self(values.into_iter().collect())
    }
}

impl<'a, A> IntoIterator for &'a PersistentHashSet<A> {
    type Item = &'a A;
    type IntoIter = hash_set::Iter<'a, A>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The iterator of [`PersistentHashSet`]. Its order is random per process.
pub mod hash_set {
    use imbl::shared_ptr::DefaultSharedPtr as Ptr;

    /// Every element of a [`super::PersistentHashSet`], in an order that is
    /// random per process.
    pub struct Iter<'a, A> {
        pub(super) inner: imbl::hashset::Iter<'a, A, Ptr>,
    }

    impl<'a, A: 'a> Iterator for Iter<'a, A> {
        type Item = &'a A;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            self.inner.size_hint()
        }
    }

    impl<'a, A: 'a> ExactSizeIterator for Iter<'a, A> {
        #[inline]
        fn len(&self) -> usize {
            self.inner.len()
        }
    }
}

// ---------------------------------------------------------------------------
// Forward only, checked by every build
// ---------------------------------------------------------------------------

/// Fails to compile when the type implements `DoubleEndedIterator`, in the
/// way `static_assertions::assert_not_impl_any!` does: both blanket
/// implementations then apply and the item path is ambiguous.
macro_rules! assert_forward_only {
    ($type:ty) => {
        const _: fn() = || {
            trait AmbiguousIfDoubleEnded<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfDoubleEnded<()> for T {}
            struct DoubleEnded;
            impl<T: ?Sized + DoubleEndedIterator> AmbiguousIfDoubleEnded<DoubleEnded> for T {}
            let _ = <$type as AmbiguousIfDoubleEnded<_>>::some_item;
        };
    };
}

// The seam enforces the forward-only rule: no iterator walks backwards. A
// reverse iterator added to the seam deletes its line here, together with a
// reverse case in `tests/persistent_collections.rs`.
assert_forward_only!(ord_map::Iter<'static, u32, u64>);
assert_forward_only!(ord_map::Keys<'static, u32, u64>);
assert_forward_only!(ord_map::Values<'static, u32, u64>);
assert_forward_only!(ord_map::Range<'static, u32, u64>);
assert_forward_only!(ord_map::IntoIter<u32, u64>);
assert_forward_only!(ord_set::Iter<'static, u32>);
assert_forward_only!(ord_set::Range<'static, u32>);
assert_forward_only!(ord_set::IntoIter<u32>);
assert_forward_only!(list::Iter<'static, u32>);
assert_forward_only!(hash_map::Iter<'static, u32, u64>);
assert_forward_only!(hash_map::Keys<'static, u32, u64>);
assert_forward_only!(hash_map::Values<'static, u32, u64>);
assert_forward_only!(hash_set::Iter<'static, u32>);

#[cfg(test)]
#[path = "collections_reverse_probe.rs"]
mod reverse_probe;
