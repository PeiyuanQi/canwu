//! Reverse-walk probe of the backend behind [`super`]: every reverse walk the
//! seam could expose (`.rev()`, `next_back`, reverse ranges, both ends of one
//! iterator), checked against `BTreeMap`/`BTreeSet` at sizes past the depth
//! where `im` 15.1 dropped elements (about 2,177 entries). The seam's public
//! iterators stay forward only until this passes on the chosen backend; it
//! reads the backend directly so that it can test what the seam hides.

use super::{PersistentList, PersistentOrdMap, PersistentOrdSet};
use crate::DeterministicRng;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

/// Sizes around and well past the three-level depth.
const SIZES: [u64; 4] = [2_200, 5_000, 9_000, 20_000];

fn key(rng: &mut DeterministicRng, space: u64) -> u32 {
    u32::try_from(rng.range(space)).expect("the key space fits in u32")
}

fn lower_bounds(rng: &mut DeterministicRng, space: u64) -> Vec<u32> {
    let mut bounds = vec![0, 1, 2_176, 2_177, 2_178, 4_999, u32::MAX];
    bounds.extend((0..24).map(|_| key(rng, space)));
    bounds
}

/// Alternates `next` and `next_back` on both iterators; they must meet in
/// the same place and yield the same items.
fn assert_both_ends<A, B, T>(mut seam: A, mut model: B, label: &str)
where
    A: DoubleEndedIterator<Item = T>,
    B: DoubleEndedIterator<Item = T>,
    T: PartialEq + std::fmt::Debug,
{
    let mut from_front = true;
    loop {
        let (left, right) = if from_front {
            (seam.next(), model.next())
        } else {
            (seam.next_back(), model.next_back())
        };
        assert_eq!(left, right, "{label}");
        if left.is_none() {
            return;
        }
        from_front = !from_front;
    }
}

fn build_map(size: u64, seed: u64) -> (PersistentOrdMap<u32, u64>, BTreeMap<u32, u64>) {
    let mut rng = DeterministicRng::from_seed(seed);
    let space = size * 2;
    let mut map = PersistentOrdMap::new();
    let mut model = BTreeMap::new();
    for _ in 0..size * 2 {
        let k = key(&mut rng, space);
        if rng.range(4) == 0 {
            assert_eq!(map.remove(&k), model.remove(&k));
        } else {
            let v = rng.next_u64();
            assert_eq!(map.insert(k, v), model.insert(k, v));
        }
    }
    (map, model)
}

fn assert_map_reverse(
    map: &PersistentOrdMap<u32, u64>,
    model: &BTreeMap<u32, u64>,
    rng: &mut DeterministicRng,
) {
    let space = u64::from(model.keys().next_back().copied().unwrap_or(0)) + 2;
    assert!(
        map.0.iter().rev().eq(model.iter().rev()),
        "reverse iteration"
    );
    assert!(map.0.keys().rev().eq(model.keys().rev()), "reverse keys");
    assert!(
        map.0.values().rev().eq(model.values().rev()),
        "reverse values"
    );
    assert_both_ends(map.0.iter(), model.iter(), "both ends");
    for bound in lower_bounds(rng, space) {
        assert!(
            map.0.range(bound..).rev().eq(model.range(bound..).rev()),
            "reverse range from {bound}"
        );
        assert!(
            map.0.range(..bound).rev().eq(model.range(..bound).rev()),
            "reverse range below {bound}"
        );
        assert!(
            map.0.range(..=bound).rev().eq(model.range(..=bound).rev()),
            "reverse range to {bound}"
        );
        assert!(
            map.0
                .range((Bound::Excluded(bound), Bound::Unbounded))
                .rev()
                .eq(model
                    .range((Bound::Excluded(bound), Bound::Unbounded))
                    .rev()),
            "reverse range after {bound}"
        );
        let upper = bound.saturating_add(900);
        assert!(
            map.0
                .range(bound..upper)
                .rev()
                .eq(model.range(bound..upper).rev()),
            "reverse range {bound}..{upper}"
        );
        assert_both_ends(
            map.0.range(bound..upper),
            model.range(bound..upper),
            "range ends",
        );
    }
}

#[test]
fn backend_ordered_map_walks_backwards_exactly() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_1001);
    for (index, size) in SIZES.into_iter().enumerate() {
        let (mut map, mut model) = build_map(size, 0x5EA1_1100 + index as u64);
        assert!(model.len() as u64 > size / 2);
        assert_map_reverse(&map, &model, &mut rng);
        // Walk a shared clone backwards after edits to the live map.
        let copy = map.clone();
        let copy_model = model.clone();
        for _ in 0..size / 4 {
            let k = key(&mut rng, size * 2);
            assert_eq!(map.remove(&k), model.remove(&k));
            let k = key(&mut rng, size * 2);
            assert_eq!(map.insert(k, 1), model.insert(k, 1));
        }
        assert_map_reverse(&copy, &copy_model, &mut rng);
        assert_map_reverse(&map, &model, &mut rng);
    }
}

fn assert_set_reverse(
    set: &PersistentOrdSet<u32>,
    model: &BTreeSet<u32>,
    rng: &mut DeterministicRng,
) {
    let space = u64::from(model.last().copied().unwrap_or(0)) + 2;
    assert!(
        set.0.iter().rev().eq(model.iter().rev()),
        "reverse iteration"
    );
    assert_both_ends(set.0.iter(), model.iter(), "both ends");
    for bound in lower_bounds(rng, space) {
        assert!(
            set.0.range(bound..).rev().eq(model.range(bound..).rev()),
            "reverse range from {bound}"
        );
        assert!(
            set.0.range(..bound).rev().eq(model.range(..bound).rev()),
            "reverse range below {bound}"
        );
        let upper = bound.saturating_add(900);
        assert!(
            set.0
                .range(bound..upper)
                .rev()
                .eq(model.range(bound..upper).rev()),
            "reverse range {bound}..{upper}"
        );
        assert_both_ends(
            set.0.range(bound..upper),
            model.range(bound..upper),
            "range ends",
        );
    }
}

#[test]
fn backend_ordered_set_walks_backwards_exactly() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_1002);
    for size in SIZES {
        let mut set = PersistentOrdSet::new();
        let mut model = BTreeSet::new();
        for _ in 0..size * 2 {
            let value = key(&mut rng, size * 2);
            if rng.range(4) == 0 {
                assert_eq!(set.remove(&value), model.take(&value));
            } else {
                assert_eq!(set.insert(value).is_none(), model.insert(value));
            }
        }
        assert_set_reverse(&set, &model, &mut rng);
        let copy = set.clone();
        let copy_model = model.clone();
        for _ in 0..size / 4 {
            assert_eq!(set.remove_min(), model.pop_first());
            let value = key(&mut rng, size * 2);
            assert_eq!(set.insert(value).is_none(), model.insert(value));
        }
        assert_set_reverse(&copy, &copy_model, &mut rng);
        assert_set_reverse(&set, &model, &mut rng);
    }
}

#[test]
fn backend_list_walks_backwards_exactly() {
    let mut rng = DeterministicRng::from_seed(0x5EA1_1003);
    let mut list = PersistentList::new();
    let mut model = Vec::new();
    for _ in 0..20_000 {
        let value = rng.next_u64();
        list.push_back(value);
        model.push(value);
    }
    for _ in 0..2_000 {
        let index = usize::try_from(rng.range(model.len() as u64)).expect("index fits");
        let value = rng.next_u64();
        list.insert(index, value);
        model.insert(index, value);
    }
    assert!(list.0.iter().rev().eq(model.iter().rev()));
    assert_both_ends(list.0.iter(), model.iter(), "both ends");
}
