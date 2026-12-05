//! Differential tests of the persistent collection seam
//! (`canwu_core::collections`) against the std collections of the same
//! content. The ordered map, set and list run at 5,000 entries and more:
//! past the size where a reverse walk of `im` 15.1's trees dropped elements
//! (about 2,177 entries), and about four levels deep in `imbl`'s ordered
//! trees. Whatever backend sits behind the seam must pass them unchanged.
//!
//! A reverse iterator or reverse range added to the seam gets its reverse
//! case here, beside the forward ones. The backend's own reverse walks are
//! probed in `src/collections_reverse_probe.rs`; the forward-only
//! assertions are compile-time items in `src/collections.rs`.

use canwu_core::DeterministicRng;
use canwu_core::collections::{
    PersistentHashMap, PersistentHashSet, PersistentList, PersistentOrdMap, PersistentOrdSet,
};
use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::ops::Bound;

const KEY_SPACE: u64 = 16_384;
const INITIAL_ENTRIES: u64 = 8_192;
const OPERATIONS: usize = 24_000;
const CHECK_EVERY: usize = 3_000;

fn key(rng: &mut DeterministicRng) -> u32 {
    u32::try_from(rng.range(KEY_SPACE)).expect("the key space fits in u32")
}

/// Lower bounds that probe the first, last, and interior leaves, keys that
/// are present and absent, and the bounds past both ends.
fn lower_bounds(rng: &mut DeterministicRng) -> Vec<u32> {
    let mut bounds = vec![0, 1, 2_176, 2_177, 2_178, 8_191, 16_383, 16_384, u32::MAX];
    bounds.extend((0..24).map(|_| key(rng)));
    bounds
}

fn assert_map_matches(
    map: &PersistentOrdMap<u32, u64>,
    model: &BTreeMap<u32, u64>,
    rng: &mut DeterministicRng,
) {
    assert_eq!(map.len(), model.len());
    assert_eq!(map.is_empty(), model.is_empty());
    assert!(map.iter().eq(model.iter()), "forward iteration diverged");
    assert!((&map.clone()).into_iter().eq(model.iter()));
    assert!(map.keys().eq(model.keys()));
    assert!(map.values().eq(model.values()));
    assert_eq!(map.iter().len(), model.len());
    assert_eq!(map.get_min(), model.first_key_value());
    assert_eq!(map.get_max(), model.last_key_value());
    for lower in lower_bounds(rng) {
        assert!(
            map.range(lower..).eq(model.range(lower..)),
            "range from {lower}"
        );
        assert!(
            map.range((Bound::Excluded(lower), Bound::Unbounded))
                .eq(model.range((Bound::Excluded(lower), Bound::Unbounded))),
            "range after {lower}"
        );
        let upper = lower.saturating_add(700);
        assert!(map.range(lower..upper).eq(model.range(lower..upper)));
        assert!(
            map.range(lower..=upper).eq(model.range(lower..=upper)),
            "range {lower}..={upper}"
        );
        // Ranges without a lower bound, as the engine walks a prefix.
        assert!(
            map.range(..lower).eq(model.range(..lower)),
            "range ..{lower}"
        );
        assert!(
            map.range(..=lower).eq(model.range(..=lower)),
            "range ..={lower}"
        );
        assert_eq!(map.get(&lower), model.get(&lower));
        assert_eq!(map.contains_key(&lower), model.contains_key(&lower));
        assert_eq!(map.get_key_value(&lower), model.get_key_value(&lower));
    }
}

#[test]
fn ordered_map_matches_btree_map_at_5000_plus_entries() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0001);
    let mut map = PersistentOrdMap::new();
    let mut model = BTreeMap::new();
    for _ in 0..INITIAL_ENTRIES {
        let (k, v) = (key(&mut rng), rng.next_u64());
        assert_eq!(map.insert(k, v), model.insert(k, v));
    }
    assert!(model.len() > 5_000);
    assert_map_matches(&map, &model, &mut rng);

    let mut shared: Option<(PersistentOrdMap<u32, u64>, BTreeMap<u32, u64>)> = None;
    for step in 1..=OPERATIONS {
        let k = key(&mut rng);
        match rng.range(20) {
            0..=10 => {
                let v = rng.next_u64();
                assert_eq!(map.insert(k, v), model.insert(k, v));
            }
            11..=15 => assert_eq!(map.remove(&k), model.remove(&k)),
            16 | 17 => {
                if let Some(value) = map.get_mut(&k) {
                    *value = value.wrapping_add(1);
                }
                if let Some(value) = model.get_mut(&k) {
                    *value = value.wrapping_add(1);
                }
            }
            18 => {
                *map.entry(k).or_default() += 3;
                *model.entry(k).or_default() += 3;
            }
            _ => {
                let v = rng.next_u64();
                let entry = map.entry(k);
                assert_eq!(entry.key(), &k);
                match rng.range(3) {
                    0 => assert_eq!(*entry.or_insert(v), *model.entry(k).or_insert(v)),
                    1 => assert_eq!(
                        *entry.or_insert_with(|| v),
                        *model.entry(k).or_insert_with(|| v)
                    ),
                    _ => {
                        entry.and_modify(|value| *value ^= v).or_insert(v);
                        model.entry(k).and_modify(|value| *value ^= v).or_insert(v);
                    }
                }
            }
        }
        if step % CHECK_EVERY == 0 {
            assert_map_matches(&map, &model, &mut rng);
            // A clone shares its root until either side writes; after edits
            // to the live map, the clone still holds exactly what it held.
            if let Some((copy, copy_model)) = shared.take() {
                assert!(!copy.ptr_eq(&map));
                assert_map_matches(&copy, &copy_model, &mut rng);
                let rebuilt: PersistentOrdMap<u32, u64> = copy_model.clone().into_iter().collect();
                assert!(!rebuilt.ptr_eq(&copy));
                assert_eq!(rebuilt, copy, "equality is by content, not by sharing");
                assert_eq!(copy == map, copy_model == model);
                assert!(copy.into_iter().eq(copy_model));
            }
            let copy = map.clone();
            assert!(copy.ptr_eq(&map));
            assert_eq!(copy, map);
            shared = Some((copy, model.clone()));
        }
    }
    assert_map_matches(&map, &model, &mut rng);
    let from_model = PersistentOrdMap::from(model.clone());
    assert_eq!(from_model, map);
    let mut extended = PersistentOrdMap::unit(u32::MAX, 0_u64);
    extended.extend(model.iter().map(|(k, v)| (*k, *v)));
    assert_eq!(extended.len(), model.len() + 1);
    assert_eq!(extended.get_max(), Some((&u32::MAX, &0)));
    assert_eq!(
        map[&model.keys().next().copied().expect("non-empty")],
        model.values().next().copied().expect("non-empty")
    );
    let copy = map.clone();
    map.clear();
    model.clear();
    assert_map_matches(&map, &model, &mut rng);
    assert_eq!(copy, from_model, "a clear leaves a clone whole");
}

fn assert_set_matches(
    set: &PersistentOrdSet<u32>,
    model: &BTreeSet<u32>,
    rng: &mut DeterministicRng,
) {
    assert_eq!(set.len(), model.len());
    assert_eq!(set.is_empty(), model.is_empty());
    assert!(set.iter().eq(model.iter()), "forward iteration diverged");
    assert!((&set.clone()).into_iter().eq(model.iter()));
    assert_eq!(set.iter().len(), model.len());
    assert_eq!(set.get_min(), model.first());
    assert_eq!(set.get_max(), model.last());
    for lower in lower_bounds(rng) {
        assert!(
            set.range(lower..).eq(model.range(lower..)),
            "range from {lower}"
        );
        assert!(
            set.range((Bound::Excluded(lower), Bound::Unbounded))
                .eq(model.range((Bound::Excluded(lower), Bound::Unbounded)))
        );
        let upper = lower.saturating_add(700);
        assert!(set.range(lower..upper).eq(model.range(lower..upper)));
        assert!(
            set.range(lower..=upper).eq(model.range(lower..=upper)),
            "range {lower}..={upper}"
        );
        assert!(
            set.range(..lower).eq(model.range(..lower)),
            "range ..{lower}"
        );
        assert!(
            set.range(..=lower).eq(model.range(..=lower)),
            "range ..={lower}"
        );
        assert_eq!(set.contains(&lower), model.contains(&lower));
    }
}

#[test]
fn ordered_set_matches_btree_set_at_5000_plus_entries() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0002);
    let mut set = PersistentOrdSet::new();
    let mut model = BTreeSet::new();
    for _ in 0..INITIAL_ENTRIES {
        let value = key(&mut rng);
        assert_eq!(set.insert(value).is_none(), model.insert(value));
    }
    assert!(model.len() > 5_000);
    assert_set_matches(&set, &model, &mut rng);

    let mut shared: Option<(PersistentOrdSet<u32>, BTreeSet<u32>)> = None;
    for step in 1..=OPERATIONS {
        let value = key(&mut rng);
        match rng.range(20) {
            0..=10 => assert_eq!(set.insert(value).is_none(), model.insert(value)),
            11..=17 => assert_eq!(set.remove(&value), model.take(&value)),
            _ => assert_eq!(set.remove_min(), model.pop_first()),
        }
        if step % CHECK_EVERY == 0 {
            assert_set_matches(&set, &model, &mut rng);
            if let Some((copy, copy_model)) = shared.take() {
                assert!(!copy.ptr_eq(&set));
                assert_set_matches(&copy, &copy_model, &mut rng);
                let rebuilt: PersistentOrdSet<u32> = copy_model.iter().copied().collect();
                assert_eq!(rebuilt, copy);
                assert_eq!(copy == set, copy_model == model);
                assert!(copy.into_iter().eq(copy_model));
            }
            let copy = set.clone();
            assert!(copy.ptr_eq(&set));
            shared = Some((copy, model.clone()));
        }
    }
    assert_set_matches(&set, &model, &mut rng);
    // Draining from the minimum visits every element in ascending order.
    let mut drained = Vec::with_capacity(set.len());
    while let Some(value) = set.remove_min() {
        drained.push(value);
    }
    assert!(drained.iter().eq(model.iter()));
    assert!(set.is_empty());
    assert_eq!(PersistentOrdSet::unit(7_u32).get_min(), Some(&7));

    // Extend from the model, then clear; a clone taken before the clear keeps
    // every element.
    set.extend(model.iter().copied());
    set.extend([u32::MAX, 0]);
    let mut extended_model = model.clone();
    extended_model.extend([u32::MAX, 0]);
    assert_set_matches(&set, &extended_model, &mut rng);
    let copy = set.clone();
    set.clear();
    assert_set_matches(&set, &BTreeSet::new(), &mut rng);
    assert_set_matches(&copy, &extended_model, &mut rng);
}

fn assert_list_matches(list: &PersistentList<u64>, model: &VecDeque<u64>) {
    assert_eq!(list.len(), model.len());
    assert_eq!(list.is_empty(), model.is_empty());
    assert!(list.iter().eq(model.iter()), "forward iteration diverged");
    assert!((&list.clone()).into_iter().eq(model.iter()));
    assert_eq!(list.iter().len(), model.len());
    assert_eq!(list.front(), model.front());
    assert_eq!(list.back(), model.back());
    for index in [
        0,
        1,
        2_176,
        2_177,
        4_095,
        4_096,
        model.len().saturating_sub(1),
        model.len(),
    ] {
        assert_eq!(list.get(index), model.get(index));
        if index < model.len() {
            assert_eq!(list[index], model[index]);
        }
    }
}

#[test]
fn list_matches_vec_at_8000_plus_entries() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0003);
    let initial: Vec<u64> = (0..INITIAL_ENTRIES).map(|_| rng.next_u64()).collect();
    let mut list = PersistentList::from(initial.clone());
    let mut model = VecDeque::from(initial);
    assert_list_matches(&list, &model);

    let mut shared: Option<(PersistentList<u64>, VecDeque<u64>)> = None;
    for step in 1..=OPERATIONS {
        let value = rng.next_u64();
        match rng.range(20) {
            0..=8 => {
                list.push_back(value);
                model.push_back(value);
            }
            9..=12 => assert_eq!(list.pop_front(), model.pop_front()),
            13..=16 if !model.is_empty() => {
                let index = usize::try_from(rng.range(model.len() as u64)).expect("index fits");
                assert_eq!(
                    list.set(index, value),
                    std::mem::replace(&mut model[index], value)
                );
            }
            _ => {
                let index = usize::try_from(rng.range(model.len() as u64 + 1)).expect("index fits");
                list.insert(index, value);
                model.insert(index, value);
            }
        }
        if step % CHECK_EVERY == 0 {
            assert_list_matches(&list, &model);
            if let Some((copy, copy_model)) = shared.take() {
                assert!(!copy.ptr_eq(&list));
                assert_list_matches(&copy, &copy_model);
                let rebuilt: PersistentList<u64> = copy_model.iter().copied().collect();
                assert_eq!(rebuilt, copy);
                assert_eq!(copy == list, copy_model == model);
            }
            let copy = list.clone();
            assert!(copy.ptr_eq(&list));
            shared = Some((copy, model.clone()));
        }
    }
    assert_list_matches(&list, &model);

    // Run-length style append and binary search, as the evidence time index
    // uses the list.
    let mut sorted = PersistentList::new();
    let mut sorted_model = Vec::new();
    for value in (0..9_000_u64).map(|value| value * 3) {
        sorted.push_back(value);
        sorted_model.push(value);
    }
    for probe in [
        0,
        1,
        3,
        6_530,
        6_531,
        6_533,
        26_997,
        26_998,
        27_000,
        u64::MAX,
    ] {
        assert_eq!(
            sorted.binary_search_by(|value| value.cmp(&probe)),
            sorted_model.binary_search_by(|value| value.cmp(&probe)),
            "probe {probe}"
        );
    }

    list.retain(|value| value % 3 != 0);
    model.retain(|value| value % 3 != 0);
    assert_list_matches(&list, &model);
    list.clear();
    assert!(list.is_empty());
    assert_eq!(PersistentList::unit(5_u64).back(), Some(&5));
}

/// A list shaped as a sliding window, pushed at the back and popped at the
/// front, as the engine's settled-boundary window is. Built this way a list
/// of 62 elements or more is in `imbl`'s tree form with a front-popped
/// chunk, where `imbl` 7.0.2's own `Vector::retain` kept the wrong elements
/// (the seam's `retain` does not use it); shorter ones are a single chunk
/// or held inline.
fn window(len: usize, rng: &mut DeterministicRng) -> (PersistentList<u64>, VecDeque<u64>) {
    let mut list = PersistentList::new();
    let mut model = VecDeque::new();
    while model.len() < len {
        for _ in 0..3 {
            let value = rng.next_u64();
            list.push_back(value);
            model.push_back(value);
        }
        assert_eq!(list.pop_front(), model.pop_front());
    }
    while model.len() > len {
        assert_eq!(list.pop_front(), model.pop_front());
    }
    (list, model)
}

fn index_below(rng: &mut DeterministicRng, bound: usize) -> usize {
    usize::try_from(rng.range(bound as u64)).expect("index fits")
}

#[test]
fn list_retain_matches_vec_on_a_popped_list() {
    type Keep = fn(usize, usize, u64) -> bool;
    let keepers: [(&str, Keep); 8] = [
        ("all", |_, _, _| true),
        ("none", |_, _, _| false),
        ("thirds", |_, _, value| value % 3 != 0),
        ("first", |position, _, _| position != 0),
        ("last", |position, len, _| position + 1 != len),
        ("middle", |position, len, _| {
            position >= len / 3 && position < 2 * len / 3
        }),
        ("first few", |position, _, _| position > 3),
        ("every 64th", |position, _, _| position % 64 != 63),
    ];
    let mut rng = DeterministicRng::from_seed(0x5EA1_0004);
    for len in [0, 1, 2, 42, 43, 64, 65, 127, 1_000, 2_177, 5_000] {
        for (name, keep) in keepers {
            for with_clone in [false, true] {
                let (mut list, mut model) = window(len, &mut rng);
                let copy = with_clone.then(|| (list.clone(), model.clone()));
                let shared = copy.as_ref().is_some_and(|(copy, _)| copy.ptr_eq(&list));
                if with_clone && len >= 42 {
                    assert!(shared, "a clone of a grown list shares its root");
                }
                let mut position = 0;
                list.retain(|value| {
                    position += 1;
                    keep(position - 1, len, *value)
                });
                assert_eq!(position, len, "{name} at {len}: one call per element");
                let mut position = 0;
                model.retain(|value| {
                    position += 1;
                    keep(position - 1, len, *value)
                });
                assert!(
                    list.iter().eq(model.iter()),
                    "{name} at {len}, clone alive {with_clone}: retain diverged"
                );
                assert_list_matches(&list, &model);
                if let Some((copy, copy_model)) = copy {
                    assert_list_matches(&copy, &copy_model);
                    if name == "all" {
                        assert_eq!(
                            copy.ptr_eq(&list),
                            shared,
                            "keeping every element leaves the list untouched"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn every_list_method_matches_vec_on_a_popped_list_with_clones_alive() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0005);
    for len in [64, 1_000, 5_000] {
        let (mut list, mut model) = window(len, &mut rng);
        for _ in 0..600 {
            // Top up at the back, so the list keeps about its length and
            // its front stays popped.
            while model.len() < len {
                let value = rng.next_u64();
                list.push_back(value);
                model.push_back(value);
            }
            let before = (list.clone(), model.clone());
            let value = rng.next_u64();
            match rng.range(7) {
                0 => {
                    list.push_back(value);
                    model.push_back(value);
                }
                1 => assert_eq!(list.pop_front(), model.pop_front()),
                2 if !model.is_empty() => {
                    let index = index_below(&mut rng, model.len());
                    assert_eq!(
                        list.set(index, value),
                        std::mem::replace(&mut model[index], value)
                    );
                }
                3 => {
                    let index = index_below(&mut rng, model.len() + 1);
                    list.insert(index, value);
                    model.insert(index, value);
                }
                4 => {
                    // Drop a few elements, not a fraction of the list.
                    let divisor = 2 + rng.range(5);
                    let drops = 1 + rng.range(4);
                    let mut dropped = 0;
                    list.retain(|value| {
                        let gone = dropped < drops && value % divisor == 0;
                        dropped += u64::from(gone);
                        !gone
                    });
                    let mut dropped = 0;
                    model.retain(|value| {
                        let gone = dropped < drops && value % divisor == 0;
                        dropped += u64::from(gone);
                        !gone
                    });
                }
                5 => {
                    for _ in 0..=rng.range(4) {
                        assert_eq!(list.pop_front(), model.pop_front());
                    }
                }
                _ => {
                    let rebuilt: PersistentList<u64> = model.iter().copied().collect();
                    assert_eq!(rebuilt, list);
                }
            }
            assert_list_matches(&list, &model);
            assert_list_matches(&before.0, &before.1);
            assert_eq!(before.0 == list, before.1 == model);
            assert_eq!(before.0.cmp(&list), before.1.cmp(&model));
        }
        list.clear();
        model.clear();
        assert_list_matches(&list, &model);
    }

    // A sorted window, as the evidence time index is after its front is
    // trimmed: binary search on a popped list.
    let mut sorted = PersistentList::new();
    let mut sorted_model = VecDeque::new();
    for value in (0..9_000_u64).map(|value| value * 3) {
        sorted.push_back(value);
        sorted_model.push_back(value);
        if value % 2 == 0 {
            assert_eq!(sorted.pop_front(), sorted_model.pop_front());
        }
    }
    let first = *sorted_model.front().expect("the window is not empty");
    for probe in [
        0,
        first - 1,
        first,
        first + 1,
        13_500,
        13_501,
        26_997,
        27_000,
    ] {
        assert_eq!(
            sorted.binary_search_by(|value| value.cmp(&probe)),
            sorted_model.binary_search_by(|value| value.cmp(&probe)),
            "probe {probe}"
        );
    }
}

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// `a` and `b` compare equal in both directions, by `Ord` too, and hash the
/// same.
fn assert_same<T: Eq + Ord + Hash + std::fmt::Debug>(a: &T, b: &T, what: &str) {
    assert_eq!(a, b, "{what}");
    assert_eq!(b, a, "{what}");
    assert_eq!(a.cmp(b), Ordering::Equal, "{what}");
    assert_eq!(hash_of(a), hash_of(b), "{what}");
}

/// `a` and `b` differ in both directions, by `Ord` too.
fn assert_differ<T: Eq + Ord + std::fmt::Debug>(a: &T, b: &T, what: &str) {
    assert_ne!(a, b, "{what}");
    assert_ne!(b, a, "{what}");
    assert_ne!(a.cmp(b), Ordering::Equal, "{what}");
    assert_eq!(a.cmp(b), b.cmp(a).reverse(), "{what}");
}

/// Indexes into a sorted run of at least 5,000 items that probe the first,
/// last, and interior leaves.
fn probe_indexes(len: usize) -> [usize; 7] {
    [0, 1, 2_176, 2_177, len / 2, len - 2, len - 1]
}

fn shuffled<T>(mut items: Vec<T>, rng: &mut DeterministicRng) -> Vec<T> {
    for index in (1..items.len()).rev() {
        let other = usize::try_from(rng.range(index as u64 + 1)).expect("index fits");
        items.swap(index, other);
    }
    items
}

/// One edit to a shared clone makes it differ from the original, in both
/// directions; editing it back makes them equal again although they no
/// longer share a root. Maps built apart in different insertion orders are
/// equal.
#[test]
fn ordered_map_equality_follows_single_edits_at_5000_plus_entries() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0005);
    let mut model = BTreeMap::new();
    while model.len() < 6_000 {
        model.insert(key(&mut rng), rng.next_u64());
    }
    let original: PersistentOrdMap<u32, u64> = model.iter().map(|(k, v)| (*k, *v)).collect();
    let keys: Vec<u32> = model.keys().copied().collect();
    let absent = (0..=u32::MAX)
        .find(|k| !model.contains_key(k))
        .expect("an absent key");
    for index in probe_indexes(keys.len()) {
        let k = keys[index];
        let value = model[&k];

        let mut edited = original.clone();
        edited.insert(k, value ^ 1);
        assert_differ(&edited, &original, "changed value");
        edited.insert(k, value);
        assert!(!edited.ptr_eq(&original));
        assert_same(&edited, &original, "value changed back");

        let mut edited = original.clone();
        assert_eq!(edited.remove(&k), Some(value));
        assert_differ(&edited, &original, "removed key");
        edited.insert(k, value);
        assert_same(&edited, &original, "key restored");
    }
    for k in [absent, u32::try_from(KEY_SPACE).expect("fits"), u32::MAX] {
        let mut edited = original.clone();
        edited.insert(k, 0);
        assert_differ(&edited, &original, "added key");
        edited.remove(&k);
        assert_same(&edited, &original, "added key removed");
    }

    let mut ascending = PersistentOrdMap::new();
    for (k, v) in &model {
        ascending.insert(*k, *v);
    }
    let mut descending = PersistentOrdMap::new();
    for (k, v) in model.iter().rev() {
        descending.insert(*k, *v);
    }
    let mut random_order = PersistentOrdMap::new();
    for (k, v) in shuffled(model.iter().map(|(k, v)| (*k, *v)).collect(), &mut rng) {
        random_order.insert(k, v);
    }
    assert!(!ascending.ptr_eq(&descending) && !ascending.ptr_eq(&random_order));
    assert_same(&ascending, &descending, "ascending and descending inserts");
    assert_same(&ascending, &random_order, "ascending and shuffled inserts");
    assert_same(&original, &random_order, "collected and shuffled inserts");
    let middle = keys[keys.len() / 2];
    descending.insert(middle, model[&middle] ^ 1);
    assert_differ(&ascending, &descending, "one value differs, built apart");
}

/// The set counterpart of the map's single-edit equality test.
#[test]
fn ordered_set_equality_follows_single_edits_at_5000_plus_entries() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0006);
    let mut model = BTreeSet::new();
    while model.len() < 6_000 {
        model.insert(key(&mut rng));
    }
    let original: PersistentOrdSet<u32> = model.iter().copied().collect();
    let values: Vec<u32> = model.iter().copied().collect();
    let absent = (0..=u32::MAX)
        .find(|k| !model.contains(k))
        .expect("an absent value");
    for index in probe_indexes(values.len()) {
        let value = values[index];
        let mut edited = original.clone();
        assert_eq!(edited.remove(&value), Some(value));
        assert_differ(&edited, &original, "removed value");
        edited.insert(value);
        assert!(!edited.ptr_eq(&original));
        assert_same(&edited, &original, "value restored");
    }
    for value in [absent, u32::try_from(KEY_SPACE).expect("fits"), u32::MAX] {
        let mut edited = original.clone();
        edited.insert(value);
        assert_differ(&edited, &original, "added value");
        edited.remove(&value);
        assert_same(&edited, &original, "added value removed");
    }

    let mut descending = PersistentOrdSet::new();
    for value in model.iter().rev() {
        descending.insert(*value);
    }
    let mut random_order = PersistentOrdSet::new();
    for value in shuffled(values.clone(), &mut rng) {
        random_order.insert(value);
    }
    assert_same(&original, &descending, "collected and descending inserts");
    assert_same(&original, &random_order, "collected and shuffled inserts");
}

/// The list counterpart: one element changed and changed back, one element
/// appended, and lists built apart by conversion and by appends.
#[test]
fn list_equality_follows_single_edits_at_5000_plus_entries() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0007);
    let values: Vec<u64> = (0..6_000).map(|_| rng.next_u64()).collect();
    let original = PersistentList::from(values.clone());
    for index in probe_indexes(values.len()) {
        let mut edited = original.clone();
        assert_eq!(edited.set(index, values[index] ^ 1), values[index]);
        assert_differ(&edited, &original, "changed element");
        edited.set(index, values[index]);
        assert!(!edited.ptr_eq(&original));
        assert_same(&edited, &original, "element changed back");
    }
    let mut appended = original.clone();
    appended.push_back(0);
    assert_differ(&appended, &original, "appended element");
    let mut inserted = original.clone();
    inserted.insert(values.len() / 2, 0);
    assert_differ(&inserted, &original, "inserted element");

    let mut pushed = PersistentList::new();
    for value in &values {
        pushed.push_back(*value);
    }
    assert!(!pushed.ptr_eq(&original));
    assert_same(&pushed, &original, "converted and appended");
}

#[test]
fn hash_map_and_set_match_by_key() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_0004);
    let mut map = PersistentHashMap::new();
    let mut map_model = BTreeMap::new();
    let mut set = PersistentHashSet::new();
    let mut set_model = BTreeSet::new();
    for step in 1..=OPERATIONS {
        let k = key(&mut rng);
        let v = rng.next_u64();
        match rng.range(10) {
            0..=5 => {
                assert_eq!(map.insert(k, v), map_model.insert(k, v));
                assert_eq!(set.insert(k).is_none(), set_model.insert(k));
            }
            6 | 7 => {
                assert_eq!(map.remove(&k), map_model.remove(&k));
                assert_eq!(set.remove(&k), set_model.take(&k));
            }
            8 => {
                *map.entry(k).or_default() += 1;
                *map_model.entry(k).or_default() += 1;
            }
            _ => {
                if let Some(value) = map.get_mut(&k) {
                    *value = value.wrapping_mul(3);
                }
                if let Some(value) = map_model.get_mut(&k) {
                    *value = value.wrapping_mul(3);
                }
            }
        }
        assert_eq!(map.get(&k), map_model.get(&k));
        assert_eq!(map.get_key_value(&k), map_model.get_key_value(&k));
        assert_eq!(map.contains_key(&k), map_model.contains_key(&k));
        assert_eq!(set.contains(&k), set_model.contains(&k));
        if step % CHECK_EVERY == 0 {
            assert_eq!(map.len(), map_model.len());
            assert_eq!(set.len(), set_model.len());
            // Iteration order is random per process; sorted, it is the content.
            let mut entries: Vec<_> = map.iter().map(|(k, v)| (*k, *v)).collect();
            entries.sort_unstable();
            assert!(
                entries
                    .into_iter()
                    .eq(map_model.iter().map(|(k, v)| (*k, *v)))
            );
            let mut keys: Vec<_> = map.keys().copied().collect();
            keys.sort_unstable();
            assert!(keys.iter().eq(map_model.keys()));
            assert_eq!(map.values().len(), map_model.len());
            let mut elements: Vec<_> = set.iter().copied().collect();
            elements.sort_unstable();
            assert!(elements.iter().eq(set_model.iter()));
            let copy = map.clone();
            assert!(copy.ptr_eq(&map));
            assert_eq!(copy, map);
        }
    }
    assert!(map.len() > 5_000);
}

/// The list's only wire form is a plain sequence in index order: exactly the
/// bytes a `Vec` of the same elements gives, which are the bytes `im`'s own
/// encoding gave before the seam (a snapshot and the decision commitment
/// carry one).
#[test]
fn list_encodes_as_the_vec_sequence() {
    let values: Vec<u64> = (0..5_000_u64)
        .map(|value| value.wrapping_mul(0x9E37_79B9))
        .collect();
    let list = PersistentList::from(values.clone());
    let encoded = serde_json::to_vec(&list).expect("encode list");
    assert_eq!(encoded, serde_json::to_vec(&values).expect("encode vec"));
    let decoded: PersistentList<u64> = serde_json::from_slice(&encoded).expect("decode list");
    assert_eq!(decoded, list);
    assert!(decoded.iter().eq(values.iter()));

    let empty = PersistentList::<u64>::new();
    assert_eq!(serde_json::to_string(&empty).expect("encode empty"), "[]");
    assert_eq!(
        serde_json::to_string(&PersistentList::from(vec!["a".to_owned(), "b".to_owned()]))
            .expect("encode strings"),
        r#"["a","b"]"#
    );
    // It refuses what a `Vec` refuses.
    assert!(serde_json::from_str::<PersistentList<u64>>(r#"{"0":1}"#).is_err());
    assert!(serde_json::from_str::<Vec<u64>>(r#"{"0":1}"#).is_err());
}
