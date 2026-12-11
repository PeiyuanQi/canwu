//! The arrival index: every held entry of every holder in one ordered map
//! keyed by (schema, learned time, holder, local ID), so a read of which
//! holders learned a record of a schema after a cut seeks past the cut in
//! each schema it names and never opens a holder ledger.
//!
//! It is derived from the entries alone, kept up to date by every insertion
//! and removal through [`crate::HolderLedgers`], built from the ledgers on
//! first need after a decode, and never encoded or committed.

use crate::{
    HolderEntry, KnowledgeQueryError, KnowledgeRecordBody, MAX_KNOWLEDGE_PAGE_SIZE, visits,
};
use canwu_core::collections::PersistentOrdMap;
use canwu_core::{
    HolderKnowledgeRecordId, KnowledgeHolderRef, KnowledgeRecordId, KnowledgeSchemaId, PersonId,
};
use canwu_time::SimTime;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Bound;
use std::sync::{Arc, OnceLock};

/// One holder's arrival of one record, as
/// [`crate::HolderLedgers::arrivals`] lists it: identities and the learned
/// time, never the record's payload, subjects, or relations.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct KnowledgeArrival {
    pub holder: KnowledgeHolderRef,
    /// The record's global ID, as a publishing system names it in
    /// `supersedes`.
    pub record: KnowledgeRecordId,
    /// The holder's own ID for the record, as a knowledge page names it.
    pub local: HolderKnowledgeRecordId,
    pub schema: KnowledgeSchemaId,
    pub learned_at: SimTime,
}

/// Where an arrivals page stopped: the last arrival it returned. The next
/// page starts strictly after it in the page order (holder, learned time,
/// local ID).
///
/// A cursor is valid only within the view, and so the boundary-system call,
/// that returned it. It carries no read cut and is not checked: used at a
/// later cut it continues by position, and so skips every later arrival of
/// the holders before it. The cut a reader takes from one boundary to the
/// next is the rule of [`crate::HolderLedgers::arrivals`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct KnowledgeArrivalCursor {
    pub holder: KnowledgeHolderRef,
    pub learned_at: SimTime,
    pub local: HolderKnowledgeRecordId,
}

/// One page of arrivals, in holder order, then the holder's own page order
/// (learned time, then local ID), with the cursor of the next page when more
/// arrivals follow.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct KnowledgeArrivalPage {
    pub arrivals: Vec<KnowledgeArrival>,
    pub next: Option<KnowledgeArrivalCursor>,
}

/// An entry's place in the index: the number its schema has in this index,
/// its learned time, its holder (shared with the holder's ledger), and its
/// local ID. A (schema, learned time) group is only a key range: it costs
/// nothing apart from its entries, and leaves with its last entry.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ArrivalKey {
    schema: u32,
    learned_at: SimTime,
    holder: Arc<KnowledgeHolderRef>,
    local: u64,
}

/// The bytes of one index slot, key and global ID: 40 on a 64-bit target.
pub(crate) const ARRIVAL_SLOT_BYTES: usize = size_of::<(ArrivalKey, KnowledgeRecordId)>();

#[cfg(target_pointer_width = "64")]
const _: () = assert!(ARRIVAL_SLOT_BYTES == 40);

/// Every held entry in one ordered map by [`ArrivalKey`], with the number
/// each schema has in it. Numbers are given in the order schemas first
/// arrive and never reused; they only group keys and never order a page.
#[derive(Clone, Default)]
pub(crate) struct ArrivalIndex {
    numbers: PersistentOrdMap<Arc<KnowledgeSchemaId>, u32>,
    schemas: PersistentOrdMap<u32, Arc<KnowledgeSchemaId>>,
    entries: PersistentOrdMap<ArrivalKey, KnowledgeRecordId>,
}

impl ArrivalIndex {
    fn number(&mut self, schema: &KnowledgeSchemaId) -> u32 {
        if let Some(number) = self.numbers.get(schema) {
            return *number;
        }
        let number =
            u32::try_from(self.schemas.len()).expect("an index holds fewer than 2^32 schemas");
        let shared = Arc::new(schema.clone());
        self.numbers.insert(Arc::clone(&shared), number);
        self.schemas.insert(number, shared);
        number
    }

    /// Files one holder's entry.
    pub(crate) fn add(
        &mut self,
        schema: &KnowledgeSchemaId,
        learned_at: SimTime,
        holder: &Arc<KnowledgeHolderRef>,
        local: u64,
        id: KnowledgeRecordId,
    ) {
        let schema = self.number(schema);
        self.entries.insert(
            ArrivalKey {
                schema,
                learned_at,
                holder: Arc::clone(holder),
                local,
            },
            id,
        );
    }

    /// Files `holder`'s `entry` of `body`.
    pub(crate) fn add_entry(
        &mut self,
        holder: &Arc<KnowledgeHolderRef>,
        entry: &HolderEntry,
        body: &KnowledgeRecordBody,
    ) {
        self.add(
            &body.schema,
            body.learned_at,
            holder,
            entry.local.get(),
            entry.record,
        );
    }

    /// Removes one holder's entry, which must be filed.
    pub(crate) fn remove(
        &mut self,
        schema: &KnowledgeSchemaId,
        learned_at: SimTime,
        holder: &Arc<KnowledgeHolderRef>,
        local: u64,
    ) {
        let removed = self.numbers.get(schema).copied().and_then(|schema| {
            self.entries.remove(&ArrivalKey {
                schema,
                learned_at,
                holder: Arc::clone(holder),
                local,
            })
        });
        debug_assert!(
            removed.is_some(),
            "a removed knowledge entry was filed in the arrival index"
        );
    }

    /// The number of filed entries.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The number of (schema, learned time) groups with an entry.
    #[cfg(test)]
    pub(crate) fn group_count(&self) -> usize {
        let mut groups = 0;
        let mut last = None;
        for key in self.entries.keys() {
            if last != Some((key.schema, key.learned_at)) {
                groups += 1;
                last = Some((key.schema, key.learned_at));
            }
        }
        groups
    }

    /// Offers `sink` every filed entry of `named` (every schema when `None`)
    /// learned strictly after `learned_after`.
    fn gather<'a>(
        &'a self,
        named: Option<&[&'a KnowledgeSchemaId]>,
        learned_after: SimTime,
        seeks: &Seeks,
        sink: &mut ArrivalSink<'a>,
    ) {
        match named {
            Some(named) => {
                for schema in named.iter().copied() {
                    if let Some(number) = self.numbers.get(schema) {
                        self.walk(*number, schema, learned_after, seeks, sink);
                    }
                }
            }
            None => {
                for (number, schema) in &self.schemas {
                    self.walk(*number, schema.as_ref(), learned_after, seeks, sink);
                }
            }
        }
    }

    /// Walks one schema's instants after `learned_after`. For each instant
    /// with an entry it seeks once to the instant and once to where the page
    /// window starts in it (after the cursor), then reads forward until the
    /// instant ends or a full page cannot take the next entry. An instant
    /// with no entry is never visited, and a schema with no entry after the
    /// cut costs the one seek that finds none.
    fn walk<'a>(
        &'a self,
        number: u32,
        schema: &'a KnowledgeSchemaId,
        learned_after: SimTime,
        seeks: &Seeks,
        sink: &mut ArrivalSink<'a>,
    ) {
        let Some(mut from) = learned_after.as_minutes().checked_add(1) else {
            return;
        };
        loop {
            let instant = ArrivalKey {
                schema: number,
                learned_at: SimTime::from_minutes(from),
                holder: Arc::clone(&seeks.lowest),
                local: 0,
            };
            let Some((first, _)) = self.entries.range(instant..).next() else {
                return;
            };
            if first.schema != number {
                return;
            }
            let learned_at = first.learned_at;
            for (key, id) in self
                .entries
                .range((seeks.start(number, learned_at), Bound::Unbounded))
            {
                if key.schema != number || key.learned_at != learned_at {
                    break;
                }
                visits::arrival_entry();
                if sink.is_done_at(&key.holder, learned_at, key.local) {
                    break;
                }
                sink.offer(&key.holder, learned_at, key.local, *id, schema);
            }
            let Some(next) = learned_at.as_minutes().checked_add(1) else {
                return;
            };
            from = next;
        }
    }
}

/// The arrival index of a [`crate::HolderLedgers`], or not built yet.
/// Ledgers made empty start with an empty index and keep it up to date
/// through every insertion and removal; decoded ledgers start without one
/// and build it on their first arrivals read, so a snapshot load builds it
/// at most once (the decoded copy the load replaces never builds it). A
/// clone copies the index as it is, built or not.
#[derive(Clone)]
pub(crate) struct LazyArrivals(OnceLock<ArrivalIndex>);

impl Default for LazyArrivals {
    fn default() -> Self {
        Self(OnceLock::from(ArrivalIndex::default()))
    }
}

impl LazyArrivals {
    /// An index to be built on first read.
    pub(crate) const fn unbuilt() -> Self {
        Self(OnceLock::new())
    }

    /// The index to keep up to date, when it is built.
    pub(crate) fn get_mut(&mut self) -> Option<&mut ArrivalIndex> {
        self.0.get_mut()
    }

    /// The index, built by `build` when it is not yet.
    pub(crate) fn get_or_build(&self, build: impl FnOnce() -> ArrivalIndex) -> &ArrivalIndex {
        self.0.get_or_init(build)
    }

    /// Whether the index is built.
    #[cfg(test)]
    pub(crate) fn is_built(&self) -> bool {
        self.0.get().is_some()
    }
}

/// The seek keys of one read: the lowest holder, and the cursor's place.
struct Seeks {
    lowest: Arc<KnowledgeHolderRef>,
    cursor: Option<(Arc<KnowledgeHolderRef>, SimTime, u64)>,
}

impl Seeks {
    /// Where the page window starts in one instant: its first key without a
    /// cursor; otherwise past the cursor's holder in an instant before the
    /// cursor's, past the cursor itself in the cursor's instant, and at the
    /// cursor's holder in a later instant. A page never re-reads the
    /// entries before the cursor.
    fn start(&self, schema: u32, learned_at: SimTime) -> Bound<ArrivalKey> {
        let key = |holder: &Arc<KnowledgeHolderRef>, local| ArrivalKey {
            schema,
            learned_at,
            holder: Arc::clone(holder),
            local,
        };
        match &self.cursor {
            None => Bound::Included(key(&self.lowest, 0)),
            Some((holder, at, local)) => match learned_at.cmp(at) {
                Ordering::Less => Bound::Excluded(key(holder, u64::MAX)),
                Ordering::Equal => Bound::Excluded(key(holder, *local)),
                Ordering::Greater => Bound::Included(key(holder, 0)),
            },
        }
    }
}

/// An arrival's place in a page: holder, learned time, local ID.
type PageKey<'a> = (&'a KnowledgeHolderRef, SimTime, u64);

/// The page being gathered: the lowest `limit + 1` arrivals after the
/// cursor, in page order, so the page knows whether more follow.
struct ArrivalSink<'a> {
    after: Option<&'a KnowledgeArrivalCursor>,
    limit: usize,
    found: BTreeMap<PageKey<'a>, (KnowledgeRecordId, &'a KnowledgeSchemaId)>,
}

impl<'a> ArrivalSink<'a> {
    fn new(after: Option<&'a KnowledgeArrivalCursor>, limit: usize) -> Self {
        Self {
            after,
            limit,
            found: BTreeMap::new(),
        }
    }

    /// Whether the page already holds one arrival more than it returns, all
    /// before this place, so neither it nor a later place of its instant
    /// (whose keys follow in page order) can enter.
    fn is_done_at(&self, holder: &KnowledgeHolderRef, learned_at: SimTime, local: u64) -> bool {
        self.found.len() > self.limit
            && self
                .found
                .last_key_value()
                .is_some_and(|(last, _)| (holder, learned_at, local) >= *last)
    }

    fn offer(
        &mut self,
        holder: &'a KnowledgeHolderRef,
        learned_at: SimTime,
        local: u64,
        id: KnowledgeRecordId,
        schema: &'a KnowledgeSchemaId,
    ) {
        let key = (holder, learned_at, local);
        if let Some(cursor) = self.after
            && key <= (&cursor.holder, cursor.learned_at, cursor.local.get())
        {
            return;
        }
        self.found.insert(key, (id, schema));
        if self.found.len() > self.limit + 1 {
            self.found.pop_last();
        }
    }

    fn finish(self) -> KnowledgeArrivalPage {
        let has_more = self.found.len() > self.limit;
        let arrivals: Vec<KnowledgeArrival> = self
            .found
            .into_iter()
            .take(self.limit)
            .map(
                |((holder, learned_at, local), (record, schema))| KnowledgeArrival {
                    holder: holder.clone(),
                    record,
                    local: HolderKnowledgeRecordId::new(local),
                    schema: schema.clone(),
                    learned_at,
                },
            )
            .collect();
        let next = if has_more {
            arrivals.last().map(|last| KnowledgeArrivalCursor {
                holder: last.holder.clone(),
                learned_at: last.learned_at,
                local: last.local,
            })
        } else {
            None
        };
        KnowledgeArrivalPage { arrivals, next }
    }
}

/// The entries a settling boundary staged with same-boundary visibility, in
/// an arrival index of their own, so that an arrivals read inside the
/// boundary seeks them by schema as it seeks the committed ledgers. The
/// runtime fills it beside [`crate::StagedKnowledgeEntries`], with the same
/// entries.
#[derive(Clone, Default)]
pub struct StagedKnowledgeArrivals {
    holders: BTreeMap<KnowledgeHolderRef, Arc<KnowledgeHolderRef>>,
    index: ArrivalIndex,
}

impl StagedKnowledgeArrivals {
    /// No staged entry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Files `holder`'s staged `entry` of `body`.
    pub fn add(
        &mut self,
        holder: &KnowledgeHolderRef,
        body: &KnowledgeRecordBody,
        entry: &HolderEntry,
    ) {
        let shared = self
            .holders
            .entry(holder.clone())
            .or_insert_with(|| Arc::new(holder.clone()));
        self.index.add_entry(shared, entry, body);
    }

    /// The number of staged entries filed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether no entry is filed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.index.len() == 0
    }
}

impl fmt::Debug for StagedKnowledgeArrivals {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StagedKnowledgeArrivals")
            .field("entries", &self.len())
            .finish_non_exhaustive()
    }
}

/// The page [`crate::HolderLedgers::arrivals`] returns.
pub(crate) fn arrivals_page(
    index: &ArrivalIndex,
    schemas: &[KnowledgeSchemaId],
    learned_after: SimTime,
    after: Option<&KnowledgeArrivalCursor>,
    limit: u32,
    staged: Option<&StagedKnowledgeArrivals>,
) -> Result<KnowledgeArrivalPage, KnowledgeQueryError> {
    if limit == 0 || limit > MAX_KNOWLEDGE_PAGE_SIZE {
        return Err(KnowledgeQueryError::InvalidLimit);
    }
    let limit = usize::try_from(limit).unwrap_or(MAX_KNOWLEDGE_PAGE_SIZE as usize);
    let mut named: Vec<&KnowledgeSchemaId> = schemas.iter().collect();
    named.sort_unstable();
    named.dedup();
    let named = (!named.is_empty()).then_some(named.as_slice());
    // The lowest holder: no key of an instant sorts before it with local 0.
    let seeks = Seeks {
        lowest: Arc::new(KnowledgeHolderRef::Person(PersonId::new(0))),
        cursor: after.map(|cursor| {
            (
                Arc::new(cursor.holder.clone()),
                cursor.learned_at,
                cursor.local.get(),
            )
        }),
    };
    let mut sink = ArrivalSink::new(after, limit);
    index.gather(named, learned_after, &seeks, &mut sink);
    if let Some(staged) = staged {
        staged.index.gather(named, learned_after, &seeks, &mut sink);
    }
    Ok(sink.finish())
}

#[cfg(test)]
mod tests {
    use super::{ARRIVAL_SLOT_BYTES, StagedKnowledgeArrivals};
    use crate::{
        HolderEntry, HolderLedgers, KnowledgeArrival, KnowledgeArrivalCursor, KnowledgeBodyDigest,
        KnowledgeHistoryView, KnowledgeOrigin, KnowledgeQuery, KnowledgeReadCut, KnowledgeRecord,
        KnowledgeRecordBody, MAX_KNOWLEDGE_PAGE_SIZE, StagedKnowledgeEntries, visits,
    };
    use canwu_core::{
        HolderKnowledgeRecordId, KnowledgeHolderRef, KnowledgeRecordId, KnowledgeRecordKind,
        KnowledgeSchemaId, PersonId,
    };
    use canwu_time::{SimDuration, SimTime};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    const HOLDERS: u64 = 2_000;
    const SCHEMAS: u64 = 50;
    /// Instants publications fall on; the cut is after the fourth.
    const DAYS: u64 = 8;
    const CUT_DAY: u64 = 4;

    fn holder(index: u64) -> KnowledgeHolderRef {
        KnowledgeHolderRef::Person(PersonId::new(index + 1))
    }

    fn schema(index: u64) -> KnowledgeSchemaId {
        KnowledgeSchemaId::new(
            KnowledgeRecordKind::new("fixture.arrivals", format!("s{index:02}")),
            1,
        )
    }

    fn day(index: u64) -> SimTime {
        SimTime::EPOCH + SimDuration::days(i64::try_from(index).unwrap())
    }

    fn body(id: u64, schema: KnowledgeSchemaId, learned_at: SimTime) -> Arc<KnowledgeRecordBody> {
        Arc::new(KnowledgeRecordBody {
            id: KnowledgeRecordId::new(id),
            schema,
            subjects: Vec::new(),
            payload: serde_json::json!({ "secret": id }),
            as_of: None,
            learned_at,
            confidence_per_mille: 1_000,
            origin: KnowledgeOrigin {
                method: "fixture".to_owned(),
                evidence: Vec::new(),
            },
        })
    }

    /// Publishes one body to each listed holder, each entry superseding
    /// what `supersedes` names for that holder.
    fn publish(
        ledgers: &mut HolderLedgers,
        published: Arc<KnowledgeRecordBody>,
        holders: impl IntoIterator<Item = (KnowledgeHolderRef, Vec<KnowledgeRecordId>)>,
    ) {
        let entries: Vec<_> = holders
            .into_iter()
            .map(|(target, supersedes)| {
                let local = ledgers
                    .get(&target)
                    .map_or(1, |ledger| ledger.next_local().get());
                (
                    target,
                    HolderEntry {
                        record: published.id,
                        local: HolderKnowledgeRecordId::new(local),
                        supersedes,
                        contradicts: Vec::new(),
                    },
                )
            })
            .collect();
        let digest = KnowledgeBodyDigest::of(&published).unwrap();
        ledgers.insert_body(published, digest, entries).unwrap();
    }

    /// 2,000 holders and 50 schemas over eight days: each body goes to a
    /// stride of holders (one body may reach a hundred holders), every holder
    /// learns records of several schemas on several days, each record of a
    /// line supersedes the holder's last one, and every seventh holder then
    /// loses its first entry, as a retirement does.
    fn ledgers() -> HolderLedgers {
        let mut ledgers = HolderLedgers::new();
        let mut last: BTreeMap<(u64, u64), KnowledgeRecordId> = BTreeMap::new();
        let mut id = 0;
        for day_index in 0..DAYS {
            for schema_index in 0..SCHEMAS {
                if (schema_index + day_index) % 3 != 0 {
                    continue;
                }
                id += 1;
                let record = KnowledgeRecordId::new(id);
                // The first body reaches every holder.
                let stride = if id == 1 { 1 } else { 20 + (schema_index % 7) };
                let offset = (schema_index * 13 + day_index) % stride;
                let holders: Vec<_> = (offset..HOLDERS)
                    .step_by(usize::try_from(stride).unwrap())
                    .map(|holder_index| {
                        let supersedes = last
                            .insert((holder_index, schema_index), record)
                            .into_iter()
                            .collect();
                        (holder(holder_index), supersedes)
                    })
                    .collect();
                publish(
                    &mut ledgers,
                    body(id, schema(schema_index), day(day_index)),
                    holders,
                );
            }
        }
        for holder_index in (0..HOLDERS).step_by(7) {
            let first = ledgers
                .get(&holder(holder_index))
                .and_then(|ledger| ledger.keys().next().copied());
            if let Some(first) = first {
                ledgers.remove_entry(&holder(holder_index), first);
            }
        }
        ledgers.refresh_commitment();
        ledgers
    }

    /// Entries staged for a read inside a boundary, as the runtime stages
    /// them: each in the overlay a holder query reads and in the staged
    /// arrival index, with the holder's next local IDs.
    fn stage(
        ledgers: &HolderLedgers,
        staged: &[(u64, u64, u64, SimTime)],
    ) -> (StagedKnowledgeEntries, StagedKnowledgeArrivals) {
        let mut entries = StagedKnowledgeEntries::new();
        let mut arrivals = StagedKnowledgeArrivals::new();
        let mut next_local = BTreeMap::new();
        for (holder_index, id, schema_index, learned_at) in staged {
            let target = holder(*holder_index);
            let local = next_local.entry(target.clone()).or_insert_with(|| {
                ledgers
                    .get(&target)
                    .map_or(1, |ledger| ledger.next_local().get())
            });
            let staged_body = body(*id, schema(*schema_index), *learned_at);
            let entry = HolderEntry {
                record: staged_body.id,
                local: HolderKnowledgeRecordId::new(*local),
                supersedes: Vec::new(),
                contradicts: Vec::new(),
            };
            *local += 1;
            arrivals.add(&target, &staged_body, &entry);
            entries
                .entry(target)
                .or_default()
                .insert(staged_body.id, (staged_body, entry));
        }
        (entries, arrivals)
    }

    /// Every page of an arrivals read, followed by its cursors.
    fn all_pages(
        ledgers: &HolderLedgers,
        schemas: &[KnowledgeSchemaId],
        learned_after: SimTime,
        limit: u32,
        staged: Option<&StagedKnowledgeArrivals>,
    ) -> Vec<KnowledgeArrival> {
        let mut arrivals = Vec::new();
        let mut after: Option<KnowledgeArrivalCursor> = None;
        loop {
            let page = ledgers
                .arrivals(schemas, learned_after, after.as_ref(), limit, staged)
                .unwrap();
            assert!(page.arrivals.len() <= usize::try_from(limit).unwrap());
            arrivals.extend(page.arrivals);
            match page.next {
                Some(next) => after = Some(next),
                None => return arrivals,
            }
        }
    }

    /// What one `FullHistory` knowledge query per holder returns, in holder
    /// order, as arrivals.
    fn per_holder_union(
        ledgers: &HolderLedgers,
        schemas: &[KnowledgeSchemaId],
        learned_after: SimTime,
    ) -> Vec<KnowledgeArrival> {
        let mut union = Vec::new();
        for holder in ledgers.keys() {
            let mut query = KnowledgeQuery {
                schemas: schemas.to_vec(),
                learned_after: Some(learned_after),
                view: KnowledgeHistoryView::FullHistory,
                limit: MAX_KNOWLEDGE_PAGE_SIZE,
                ..KnowledgeQuery::default()
            };
            let ledger = ledgers.get(holder).unwrap();
            loop {
                let read_cut = KnowledgeReadCut {
                    boundary: None,
                    holder_projection_root: ledger.projection_root().unwrap(),
                    holder_overlay_root: None,
                };
                let page = crate::query_records(ledgers, holder.clone(), &query, read_cut).unwrap();
                union.extend(page.records.iter().map(|view| KnowledgeArrival {
                    holder: holder.clone(),
                    record: ledger.id_of(view.id).unwrap(),
                    local: view.id,
                    schema: view.schema.clone(),
                    learned_at: view.learned_at,
                }));
                match page.next {
                    Some(next) => query.after = Some(next),
                    None => break,
                }
            }
        }
        union
    }

    /// On 2,000 holders and 50 schemas, the arrivals after a cut, paged
    /// through their cursors at several page sizes, are exactly the union of
    /// one knowledge query per holder, in holder order: for a few named
    /// schemas, for every schema named, and for no schema named (every
    /// schema). Entries a holder lost are in neither. No arrival carries a
    /// payload: the type has no field for one, and the encoded page names no
    /// payload value.
    #[test]
    fn arrivals_equal_the_union_of_per_holder_queries() {
        let ledgers = ledgers();
        assert_eq!(ledgers.len(), usize::try_from(HOLDERS).unwrap());
        let every: Vec<_> = (0..SCHEMAS).map(schema).collect();
        let few = vec![schema(3), schema(17), schema(17), schema(42)];
        let cut = day(CUT_DAY - 1);
        for (schemas, limits) in [
            (few.clone(), &[1_u32, 7, 1_000][..]),
            (every.clone(), &[997][..]),
            (Vec::new(), &[1_000][..]),
        ] {
            let union = per_holder_union(&ledgers, &schemas, cut);
            assert!(union.len() > 100, "the fixture has arrivals after the cut");
            for limit in limits {
                assert_eq!(
                    all_pages(&ledgers, &schemas, cut, *limit, None),
                    union,
                    "schemas {schemas:?}, limit {limit}"
                );
            }
        }
        let page = ledgers.arrivals(&few, cut, None, 10, None).unwrap();
        let encoded = serde_json::to_string(&page).unwrap();
        assert!(!encoded.contains("secret") && !encoded.contains("payload"));
        assert_eq!(ARRIVAL_SLOT_BYTES, 40);
    }

    /// A read whose named schemas had no arrival after the cut reads no
    /// entry, committed or staged, of the index or of any holder ledger, and
    /// hashes nothing, while other schemas learned after the cut and the
    /// boundary staged 300 entries of other schemas; the read takes the
    /// arrival indexes alone, so it cannot open a holder ledger. A read with
    /// arrivals reads exactly them.
    #[test]
    fn a_quiet_cut_reads_no_entry() {
        let ledgers = ledgers();
        let last = day(DAYS - 1);
        let now = day(DAYS);
        // Staged now: 150 entries each of schemas 1 and 4.
        let staged: Vec<_> = (0..300)
            .map(|index| {
                (
                    index,
                    1_000_000 + index,
                    if index % 2 == 0 { 1 } else { 4 },
                    now,
                )
            })
            .collect();
        let (_, staged) = stage(&ledgers, &staged);
        assert_eq!(staged.len(), 300);
        // Schema 0 is published on days 0, 3, and 6; schema 3 too.
        for (schemas, cut) in [
            (vec![schema(0)], last),
            (vec![schema(0), schema(3)], day(6)),
            (Vec::new(), now),
            (vec![schema(SCHEMAS + 1)], SimTime::EPOCH),
        ] {
            visits::reset();
            let page = ledgers
                .arrivals(&schemas, cut, None, 100, Some(&staged))
                .unwrap();
            assert!(page.arrivals.is_empty() && page.next.is_none());
            assert_eq!(visits::arrival_entries(), 0, "{schemas:?} after {cut:?}");
            assert_eq!(visits::counts(), (0, 0));
        }
        // Schema 1 is published on days 2 and 5: after day 6 only its 150
        // staged entries arrived, and they are all that is read.
        visits::reset();
        let page = ledgers
            .arrivals(&[schema(1)], day(6), None, 1_000, Some(&staged))
            .unwrap();
        assert_eq!(page.arrivals.len(), 150);
        assert_eq!(visits::arrival_entries(), 150);
        assert_eq!(visits::counts(), (0, 0));
    }

    /// Staged entries join the page as a per-holder query with the same
    /// overlay sees them. A decoded copy builds its index on its first read
    /// and reads the same pages. A change to a clone leaves the original's
    /// pages as they were. An invalid page size is refused.
    #[test]
    fn staged_decoded_and_cloned_ledgers_read_the_same_arrivals() {
        let ledgers = ledgers();
        let cut = day(CUT_DAY - 1);
        let schemas = vec![schema(5), schema(9)];
        let (staged_entries, staged) = stage(
            &ledgers,
            &[
                (3, 1_000_000, 5, day(DAYS)),
                (4, 1_000_001, 6, day(DAYS)),
                (1_999, 1_000_002, 5, day(DAYS)),
            ],
        );
        let mut merged = ledgers.clone();
        for (holder, entries) in &staged_entries {
            merged = merged.with_staged(holder, entries).unwrap();
        }
        let expected = per_holder_union(&merged, &schemas, cut);
        let with_staged = all_pages(&ledgers, &schemas, cut, 5, Some(&staged));
        assert_eq!(with_staged, expected);
        assert_eq!(
            with_staged.len(),
            all_pages(&ledgers, &schemas, cut, 5, None).len() + 2
        );

        let decoded: HolderLedgers =
            serde_json::from_value(serde_json::to_value(&ledgers).unwrap()).unwrap();
        assert!(!decoded.arrival_index_built());
        for schemas in [schemas.clone(), Vec::new()] {
            assert_eq!(
                all_pages(&decoded, &schemas, cut, 13, None),
                all_pages(&ledgers, &schemas, cut, 13, None)
            );
        }
        assert!(decoded.arrival_index_built());

        let before = all_pages(&ledgers, &schemas, cut, 13, None);
        let mut copy = ledgers.clone();
        let late = body(2_000_000, schema(5), day(DAYS));
        let entry = HolderEntry {
            record: late.id,
            local: HolderKnowledgeRecordId::new(1),
            supersedes: Vec::new(),
            contradicts: Vec::new(),
        };
        copy.insert(KnowledgeRecord::assemble(&holder(0), &entry, &late));
        assert_eq!(all_pages(&ledgers, &schemas, cut, 13, None), before);
        assert_eq!(
            all_pages(&copy, &schemas, cut, 13, None).len(),
            before.len() + 1
        );
        for limit in [0, MAX_KNOWLEDGE_PAGE_SIZE + 1] {
            assert_eq!(
                ledgers.arrivals(&schemas, cut, None, limit, None),
                Err(crate::KnowledgeQueryError::InvalidLimit)
            );
        }
    }

    /// CM Design (a): the index tracks held entries, not written ones.
    /// Retiring an entry removes its index entry, and its group with it
    /// when it was the group's last.
    #[test]
    fn retiring_an_entry_removes_its_index_entry() {
        let mut ledgers = HolderLedgers::new();
        let line = schema(0);
        let first = body(1, line.clone(), day(0));
        publish(
            &mut ledgers,
            Arc::clone(&first),
            (0..3).map(|index| (holder(index), Vec::new())),
        );
        publish(
            &mut ledgers,
            body(2, line.clone(), day(1)),
            [(holder(0), vec![first.id])],
        );
        assert_eq!(ledgers.arrival_index_counts(), (4, 2));
        let listed = |ledgers: &HolderLedgers| -> Vec<(KnowledgeHolderRef, KnowledgeRecordId)> {
            all_pages(
                ledgers,
                std::slice::from_ref(&line),
                SimTime::from_minutes(i64::MIN),
                10,
                None,
            )
            .into_iter()
            .map(|arrival| (arrival.holder, arrival.record))
            .collect()
        };
        assert!(listed(&ledgers).contains(&(holder(0), first.id)));
        assert_eq!(
            ledgers.retire_superseded_by(&holder(0), KnowledgeRecordId::new(2)),
            1
        );
        assert_eq!(ledgers.arrival_index_counts(), (3, 2));
        assert!(!listed(&ledgers).contains(&(holder(0), first.id)));
        for index in 1..3 {
            ledgers.remove_entry(&holder(index), first.id);
        }
        // Day 0's group left with its last entry.
        assert_eq!(ledgers.arrival_index_counts(), (1, 1));
    }

    /// CM Design (b): 400 instants of publish, supersede, and retire on
    /// three lines for 20 holders leave the index's entry count and group
    /// count flat: each holder holds its current record of each line, and
    /// only the latest instant's groups remain.
    #[test]
    fn publish_supersede_retire_cycles_keep_the_index_flat() {
        let mut ledgers = HolderLedgers::new();
        let mut current: BTreeMap<(u64, u64), KnowledgeRecordId> = BTreeMap::new();
        let mut id = 0;
        for instant in 0..400 {
            for line in 0..3 {
                id += 1;
                let record = KnowledgeRecordId::new(id);
                let holders: Vec<_> = (0..20)
                    .map(|index| {
                        let supersedes =
                            current.insert((index, line), record).into_iter().collect();
                        (holder(index), supersedes)
                    })
                    .collect();
                publish(&mut ledgers, body(id, schema(line), day(instant)), holders);
                for index in 0..20 {
                    ledgers.retire_superseded_by(&holder(index), record);
                }
            }
            assert_eq!(
                ledgers.arrival_index_counts(),
                (60, 3),
                "after instant {instant}"
            );
            assert_eq!(ledgers.entry_count(), 60);
        }
    }

    /// A cursor resumes where it stopped: paging one holder's 2,000 entries
    /// of one instant one at a time reads at most three index entries a
    /// page (the page, the one more that shows a next page, and the one
    /// that ends the walk), never the entries before the cursor.
    #[test]
    fn a_cursor_resumes_without_rereading_its_holder() {
        let mut ledgers = HolderLedgers::new();
        let line = schema(0);
        for id in 1..=2_000 {
            publish(
                &mut ledgers,
                body(id, line.clone(), day(1)),
                [(holder(0), Vec::new())],
            );
        }
        publish(
            &mut ledgers,
            body(2_001, line.clone(), day(1)),
            [(holder(1), Vec::new())],
        );
        let mut after: Option<KnowledgeArrivalCursor> = None;
        let mut pages = 0;
        loop {
            visits::reset();
            let page = ledgers
                .arrivals(std::slice::from_ref(&line), day(0), after.as_ref(), 1, None)
                .unwrap();
            assert!(visits::arrival_entries() <= 3, "page {pages}");
            pages += 1;
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 2_001);
    }
}
