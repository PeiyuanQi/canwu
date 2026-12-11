# Knowledge Arrivals Read

Status: implemented for the next release (package G-130). It closes downstream
gap G-130: no read says which holders learned a record of a schema since a
cut. It changes `canwu-knowledge`, `canwu-sim`, and `canwu-api`. Same version
only: no compatibility work with earlier bytes or hashes.

## Problem

The row, as filed:

> **Read:** `SimulationView::knowledge_arrivals(schemas, learned_after:
> SimTime, after: Option<cursor>, limit)` → a page of `(KnowledgeHolderRef,
> record id, schema)`, ids only and never payloads, under the reader's
> existing read grant for those schemas, holders in canonical order.
> **Acceptance (Canwu tests):** on 2,000 holders and 50 schemas the page
> equals the union of the per-holder queries; a boundary with no arrival of
> the named schemas answers without visiting a ledger; no payload, and no
> holder or schema outside the grant, is exposed; identical after seal,
> restore and `fork`.

`KnowledgeQuery` and `knowledge_heads` answer for one holder. A rule of the
form "when any of M people learns X" costs M queries a boundary, and M grows
with the downstream roster.

## Contract

`SimulationView::knowledge_arrivals(schemas: &[KnowledgeSchemaId],
learned_after: SimTime, after: Option<&KnowledgeArrivalCursor>, limit: u32)
-> Result<KnowledgeArrivalPage, CanwuError>`.

- **What it lists.** One `KnowledgeArrival { holder, record, local, schema,
  learned_at }` per held entry of the named schemas learned strictly after
  `learned_after`. `record` is the global ID (what a publisher names in
  `supersedes`), `local` the holder's own ID (what a knowledge page names).
  No payload, subject, relation, confidence, or origin. An empty `schemas`
  names every schema, as in `KnowledgeQuery`; repeats are ignored.
- **Reference answer.** The pages are exactly the union, over every holder in
  holder order, of a `FullHistory` `knowledge_records` page with the same
  schemas and `learned_after`, at the same cut. So an entry that has left its
  holder (retired under `RetireWhenSuperseded`, or removed) is not listed; a
  superseded entry still held is; and the records the settling boundary
  staged are listed as `knowledge_records` lists them (the same overlay).
- **Order and cursor.** Canonical holder order (`KnowledgeHolderRef`'s
  order), then the holder's page order: learned time, then local ID. The
  cursor is typed, `KnowledgeArrivalCursor { holder, learned_at, local }`,
  the last arrival of the previous page; the next page starts strictly after
  it. A cursor is valid only within the view, and so the handler call, that
  returned it. It is not bound to a read cut and is not checked: kept across
  boundaries it would continue by position and skip the later arrivals of
  every holder before it.
- **Cut rule.** The cut is a learned time. An entry's learned time is the
  time of the boundary that published it, in whole minutes, so nothing is
  learned strictly between two boundary times; but entries learned at a time
  `T` can commit after a reader at `T` ran: those published in phase 13,
  those with next-boundary visibility, and those of a later boundary at the
  same instant `T` (Canwu settles boundaries at the current instant, for
  zero-delay follow-ups, budget deferral, and report wakes). A reader that
  cuts at the time of its last read loses them. The rule, which CM's readers
  follow exactly:

  > A reader whose last read was at a boundary of time `T` reads next with
  > `learned_after` one minute before `T`
  > (`SimTime::from_minutes(T.as_minutes() - 1)`), so the read returns every
  > arrival learned at `T` or later. It must remember every (holder, record)
  > pair it has seen with a learned time of `T`, seen at any of its reads at
  > any boundary at `T`, not only the last one, and drop those pairs from what
  > the read returns. Pairs learned before `T` may be forgotten. A first read
  > uses `SimTime::from_minutes(i64::MIN)` and remembers nothing. Read so,
  > every entry held at a read is reported once, at the first read that sees
  > it, whatever the boundary instants. An entry that leaves its holder
  > (retired or removed) before any read sees it is never reported.

  `the_cut_rule_loses_no_arrival` reads by this rule at every boundary of a
  run with two boundaries at one instant, each publishing in phase 4 (same-
  and next-boundary visibility) and phase 13, and checks at every read that
  the pairs reported so far are every visible arrival, with none reported
  twice, while the reader remembers only the pairs learned at its last
  read's time. A cut at the time of the last read loses the phase-13, next-boundary,
  and same-instant ones.
- **Page size.** 1 to `MAX_KNOWLEDGE_PAGE_SIZE` (1,000), as a knowledge
  query; another size is refused with `KnowledgeLimitExceeded`.
- **Grant.** The declared `canwu.core.knowledge` read, the existing grant of
  every boundary-system knowledge read. It covers every holder and every
  schema: Canwu has no per-schema or per-holder knowledge grant. A reader
  without it is refused with `UndeclaredStateRead`, so it is shown nothing,
  not a filtered page.
- **Omniscient.** This is a boundary-system read: it lists every holder's
  arrivals, whoever reads. It is not an actor-facing or authorization API;
  code acting for one actor must not show it what other holders learned.
- **Cost.** The read never opens a holder ledger. Per page, in the committed
  arrival index and in the boundary's staged one, it seeks once for each
  (named schema, instant after the cut) that holds an entry, plus once to
  find no further instant, and once more inside each such instant to the
  page window: past the cursor's holder in an instant before the cursor's,
  past the cursor in the cursor's instant, at the cursor's holder in a later
  one. It then reads at most `limit + 2` entries of the instant. A schema
  with no arrival after the cut costs one seek, and no page re-reads what
  lies before its cursor. The cost scales with every holder's arrivals of
  the named schemas after the cut, not with the holders a rule cares
  about.

`HolderLedgers::arrivals(schemas, learned_after, after, limit, staged)` is
the same read on the ledgers, for a host or tool holding them.

## The arrival index

`HolderLedgers` keeps, beside its holders, one persistent ordered map of
every held entry, keyed `(schema number, learned time, holder, local ID)`,
to the global ID. The schema number is a `u32` the index gives each schema
on first sight (two small maps translate); the holder is an
`Arc<KnowledgeHolderRef>` shared with the holder's ledger (which keeps it
beside its plain holder field), so a key is 32
bytes and a slot 40 (asserted at compile time on 64-bit targets). A
(schema, instant) group is only a key range: it has no node or map of its
own, and leaves with its last entry. A quiet schema is a missing number or
one empty seek.

It is derived state, like each holder's page and current-record indexes:
filed by every insertion (`insert`, `insert_publication`), removed by every
removal (`remove_entry`, and so `remove_body` and `retire_superseded_by`;
a debug assertion checks the entry was filed), and neither encoded nor
committed. It tracks held entries, not written ones. Ledgers made empty keep
it from the start. Decoded ledgers start without it and build it from their
entries on their first arrivals read (a `OnceLock`). A snapshot load
decodes the ledgers, rebuilds them from the journal, and keeps the rebuilt
copy; the rebuild starts unindexed too (`HolderLedgers::new_unindexed`), so
neither copy files an entry during the load, and the kept one builds its
index on its first arrivals read from the entries then held: one insertion
per held entry, not one per entry ever written. The start-of-boundary copy
shares the knowledge `Arc` with the live state, so a build during a
boundary serves the live ledgers and every later boundary. A
clone copies it as it is; `ptr_eq` does not compare it, as it is derived
from the holders `ptr_eq` compares.

The merged copy the per-holder overlay read uses (`with_staged`) does not
file its staged entries: it drops the index it cloned and would build its
own if read. The boundary keeps a `StagedKnowledgeArrivals` instead, an
index of the same shape filled beside the staged overlay as settlement
stages same-boundary entries, and the arrivals read seeks it as it seeks
the committed index.

## Alternatives rejected

- **A persisted index in the snapshot and the commitment.** It would move the
  snapshot and commitment formats and grow every save, for state the entries
  already determine. Derived, it costs one index insertion per held entry
  on the first arrivals read after a load, and nothing on a load that is
  never read.
- **Holder-first index (holder, schema, time).** Holder order would come free,
  but finding the holders with an arrival after the cut would visit every
  holder that ever held the schema: a quiet boundary would not be free.
- **Per-schema "last learned" marks only.** Enough for the quiet answer, but a
  non-quiet page would still walk every holder's page index.
- **Filtering out an ungranted schema.** There is no per-schema grant to filter
  by; the existing grant is all-or-nothing, and refusing the call is clearer
  than an empty page that looks quiet.
- **A cursor bound to the read cut (as `KnowledgeCursor` is).** It would need
  a cut root over every holder, which no ledger keeps; the domain-record
  pages use a plain exclusive position, and so does this.
- **Nested maps per schema and instant (the first build).** About 200 bytes
  per entry plus at least 1.5 KB per (schema, instant) group, about 1,800
  groups a year at CM's daily and monthly cadence. The flat map has no group
  cost.
- **Filtering the staged overlay by schema while walking it.** Still a walk
  of every staged entry on every page; a staged index costs one map slot per
  staged entry for the boundary's life.

## Persistence and replay

No format number moves: the snapshot, commitment, checkpoint/journal, paged
envelope, and continuation formats are unchanged, and so is the knowledge
commitment root. No plugin semantic hash moves. A save of 0.30.0 loads on
this build and its index is built once, on its first arrivals read. The answer depends only
on the committed ledgers and the boundary's staged entries, so a live run, a
run that seals every boundary, runs restored from a continuation checkpoint,
a snapshot, or a paged checkpoint, a fork, and exact replay read the same
pages.

## Known limits

- **Memory, from the types (64-bit, imbl 7.0.2, 16 slots a node).** A slot
  is 40 bytes. A leaf is one allocation of 672 bytes (16 slots, the chunk's
  two counters, the `Arc` counts), so 42 bytes an entry when full and 84
  when half full, which is where an append-ordered insertion leaves it
  (imbl splits at the median); branches add about 5 to 10 bytes an entry.
  So 47 to 94 bytes per held entry, near 90 for CM's writes, which append
  each schema's new instant; 0 bytes per (schema, instant) group; about 150
  to 250 bytes per schema ever seen (its number is never reused); per
  holder, an 8-byte pointer and one shared `Arc` (16 bytes of counts and a
  copy of the holder reference), kept beside the plain field so that
  `HolderLedger::holder()` stays `const`. Every run that read arrivals, or
  made its ledgers with `new()`, pays it; loaded ledgers that are never
  read for arrivals do not. Measured from the types, not a heap profile.
- **An early cut is not cheap.** Each page seeks every instant after the cut
  in each named schema, so `learned_after` far in the past costs one seek
  per (schema, instant) of that history, on every page. Use the cut rule.
- **Cost scales with all holders.** A page reads the arrivals of every
  holder, not of a roster a rule watches: a rule that cares about ten
  people among a hundred thousand pays for the hundred thousand's arrivals
  of the named schemas.
- **First read after a load.** Every load (snapshot, continuation, paged
  checkpoint) builds the index on its first arrivals read: a walk of every
  held entry and one index insertion each, once, inside that read.
- **No host read.** The read is on `SimulationView` only; a trusted host
  holding the ledgers can call `HolderLedgers::arrivals` on
  `knowledge().records`, but `CanwuRun` has no method for it.
- **No subscription.** A rule still reads each boundary; the read is one call
  instead of one per holder.
- **No benchmark.** Cost is proved structurally and by visit counts in
  tests, not timed.

## Decision for CM Design

- **A cut by commit position rather than learned time.** The learned-time
  cut needs the rule above (cut one minute before the last read and drop
  the remembered pairs learned at that read's time). A
  cut by commit position (for example the boundary ID or a per-ledger commit
  sequence) would let a reader cut exactly at its last read, at the cost of
  one more field per entry and a format change. Not built.

## Acceptance mapping

- *On 2,000 holders and 50 schemas the page equals the union of the
  per-holder queries:* `canwu-knowledge` `arrivals::tests::
  arrivals_equal_the_union_of_per_holder_queries` (2,000 holders, 50
  schemas, page sizes 1, 7, 997, 1,000; named, all named, none named; with
  retired entries). Also the randomized ledger model test checks the index
  after every publication, removal, retirement, and decode, and
  `gap_g130_sim_knowledge_arrivals` checks it in a running boundary against
  `knowledge_records`.
- *A boundary with no arrival of the named schemas answers without visiting
  a ledger:* structural (the read takes the arrival index and the staged
  entries only, never a `HolderLedger`) and counted:
  `arrivals::tests::a_quiet_cut_reads_no_entry` reads zero index entries,
  committed or staged, zero page entries, and hashes nothing for quiet
  schemas while other schemas learn and the boundary has staged 300 entries
  of other schemas; a read with staged arrivals reads exactly them.
- *CM Design's named tests:* `retiring_an_entry_removes_its_index_entry`
  (the entry and, with its last entry, its group leave the index) and
  `publish_supersede_retire_cycles_keep_the_index_flat` (400 instants of
  publish, supersede, and retire on three lines leave the entry count and
  the group count flat).
- *The cursor resumes in O(log n):* `a_cursor_resumes_without_rereading_its_holder`
  pages one holder's 2,000 entries of one instant one at a time, at most
  three index entries read a page.
- *The cut rule loses nothing:* `gap_g130_sim_knowledge_arrivals::
  the_cut_rule_loses_no_arrival`.
- *No payload, and no holder or schema outside the grant, is exposed:* the
  arrival type has no payload field; both tests check the encoded page holds
  no payload; a system without `canwu.core.knowledge` is refused
  (`UndeclaredStateRead`) in `gap_g130_sim_knowledge_arrivals`.
- *Identical after seal, restore and `fork`:* `gap_g130_sim_knowledge_arrivals`
  compares the probe's pages each boundary across a full run, a run sealing
  every boundary, runs restored from a continuation checkpoint, a snapshot,
  and a paged checkpoint, and a fork, and replays the full run exactly;
  `staged_decoded_and_cloned_ledgers_read_the_same_arrivals` checks a decoded
  copy and a clone.
