# Deleted-record watermarks (G-137)

Status: built on branch `fix/g138-g137` (unreleased; no version bump in this
change).

## Problem

Downstream gap G-137 (Low), verbatim:

> At 0.27.0 [a delete] nulls the payload, but the deleted-record marker stays
> for the life of the run, so every retired record leaves a marker.
> **Contract:** a deleted-record marker can leave, through a kind's declared
> non-reuse of identities or a per-kind watermark after a release.
> **Acceptance (Canwu test):** after a release, the markers of a non-reusing
> kind below its watermark are gone, and a create with a released id is still
> refused.

The package brief adds two requirements. A save and restore after the release
keeps the watermark. A kind that did not opt in keeps every marker exactly as
today.

A delete (`DomainRecordMutation::Delete`, 0.27.0) replaces a record's payload
with JSON `null` and its references with none. It keeps the record in the
store as a marker (`DomainRecordLifecycle::Deleted`). The marker is how the
kernel refuses to reuse an identity: `Create` refuses any reference the store
holds, the marker included. A downstream that mints a fresh id for every
order, case or report, and deletes the record when it ends, therefore keeps
one marker for every record it ever made. Each marker sits in the HAMT, in an
ordered key page, and in the primary Patricia root of the commitment (a
marker has no references and no successor, so it is in none of the three
reverse-index roots), so it is also in every continuation checkpoint.

## Contract

A record schema declares how the kind reuses identities:

```rust
pub enum DomainRecordIdentityReuse { Refused /* default */, Watermarked }
pub struct DomainRecordSchema { /* ... */ pub identity_reuse: DomainRecordIdentityReuse, /* ... */ }
```

- **`Refused`** (the default, and every existing schema) behaves exactly as
  before. Every marker stays, and a create of a marked id is
  `DuplicateDomainRecord`. The field is omitted from the schema's encoding
  when it is `Refused`. A schema that did not opt in therefore encodes,
  hashes and registers byte for byte as in 0.30.0.
- **`Watermarked`** is allowed only for `DomainRecordClass::Record` kinds.
  Schema validation refuses it on an entity class ("only domain record schemas
  may watermark their identities").
- **The watermark** of a watermarked kind is the greatest id the store holds
  for the kind, live or marked, in the canonical byte order of the id string
  (the store's own key order). It is not persisted separately: it is a
  function of the store, so a fork, a replay, a snapshot, a continuation
  checkpoint and a restore all have it.
- **Create** of a watermarked kind refuses an id at or below the watermark
  with the new `ErrorCode::DomainRecordIdentityBelowWatermark`. It still
  refuses an id the store holds with `DuplicateDomainRecord`, which is checked
  first. A plugin reads the watermark with
  `SimulationView::domain_record_watermark(kind)` before it proposes, and
  records a refusal of a host-chosen id as its own rejection, the same way a
  plugin checks `domain_record` before a create today. A proposal that
  creates below the watermark anyway fails its boundary, like a duplicate
  create today (CM Design accepted this reading, review r1 R2).
- **A watermarked kind's creates stay in one write stage** (review r1 R1,
  CM Design ruling (a), narrowed by CM Design on 2026-12-10). A boundary
  commits record writes stage by stage (maintenance, ordinary, transition,
  aggregation, perspective, deferred), and the create check compares with
  the greatest id after the earlier stages. A boundary system lists the
  record kinds it creates in `BoundarySystemContract::creates` (a subset of
  `writes`; omitted from the encoding when empty). A create of a
  watermarked kind from a system that does not list it fails the boundary
  with `UndeclaredStateWrite`. Registration refuses a watermarked kind whose
  creating systems sit in more than one write stage, with
  `InvalidPluginRegistration` naming the kind and both create stages, in
  either registration order (schema before or after its systems). Two
  systems cannot write one state in one stage, so the kind has one creating
  system, whose creates commit in minting order. Updates, retirements and
  deletes may come from systems in any stage; see "Writes in other stages".
  Owner-authorized maintenance may create the kind without a declaration:
  its commit is verified against, and applied only on, the exact source
  root, before any system of the boundary runs, so it never sits between a
  creator's read of the watermark and the creator's commit.
- **Markers leave in the commit.** After a mutation bundle has validated, the
  kernel removes from the bundle's result:
  - every record the bundle deleted in a watermarked kind, except the kind's
    greatest id;
  - the previous greatest id's marker, when the bundle created a greater id of
    that kind.

  So a watermarked kind keeps at most one marker, the watermark's own. The
  result depends only on the bundle's effects, not on the order of its
  requests. The boundary record keeps the `Deleted` change, so the history
  still says the record was deleted.
- **A dropped record** reads as absent (`domain_record` is `None`). A new
  reference to it is refused as a missing record, like any reference to an
  absent record. A knowledge record whose subject names it stays valid: a
  subject check accepts an absent id of a watermarked kind below the
  watermark (`released_domain_record_identity`). Its replaced versions resolve
  as before while evidence keeps them. The commit pins the marker's own
  version when its boundary is already sealed, as it pins any replaced
  version.

### What the downstream must do

Mint the ids of a watermarked kind from one counter that only grows, in a form
whose byte order is its numeric order: a fixed width with leading zeros
(`format!("{n:020}")`), or any other prefix-free increasing encoding. An id
the counter skipped is refused once a greater id exists, because the kernel
cannot tell a skipped id from a dropped one. Ids minted out of order are
refused, not reordered. Keep the kind's creates in one writer system, and
list the kind in that system's `creates`; registration refuses creates in
two write stages, and a boundary refuses a create from a system that does
not list the kind. A separate system in another stage may update, retire
or delete the kind, for example a phase-12 sweep that expires entries
created in phase 7.

### Writes in other stages

CM Design narrowed the registration rule to creates on 2026-12-10, on the
condition that no non-create write in a second stage can reorder ids, move
the watermark, or drop a marker wrongly. The checks:

- **No non-create write moves the watermark.** An update or retirement
  changes no identity. A delete keeps the greatest id's marker (the drop
  skips the kind's greatest id), and only a create of a greater id drops it.
  So the watermark never falls, and a delete in any stage leaves the
  watermark a creator read in its own phase unchanged.
- **A delete below the watermark** drops its marker in its own stage's
  bundle, as it would in the creating stage. It is not the greatest id, so
  no later create check depends on it.
- **A delete of the greatest record** keeps its marker as the watermark. If
  the creating stage comes later in the same boundary and creates a greater
  id, that bundle finds the marker as the kind's greatest before it and
  drops it, the same rule as across boundaries. If the creating stage came
  earlier and already created a greater id, the deleted record is no longer
  the greatest and its marker drops.
- **A retirement in one stage and the deletion in another** (the same
  boundary or a later one) is two changes of one record. The validation
  audit walks a boundary's changes in commit order, so the deletion's
  dropped marker is accepted and the retirement's version is restored
  before the walk reaches it.
- **A delete in the same boundary as a create.** Each stage's bundle drops
  from its own effects against the store it commits to. A replay that
  groups the boundary's changes differently drops the same markers: a
  deleted record leaves unless it is the greatest after the bundle, and the
  previous greatest marker leaves when a greater id is created, whichever
  bundle holds the delete.

The test `a_kind_created_in_phase_7_and_swept_in_phase_12_drops_its_markers`
runs each case and audits the history from a full snapshot.

### Why markers leave at the commit, not at a release

The brief suggested dropping markers at `release_evidence`. That would make a
release change the record store, so a released run would hold a different
state and different hashes from the same run unreleased. G-119's contract,
the continuation gate (`canwu-api` feature `continuation-gate`, which shadows
each run with a seal and release copy and compares hashes) and the lockstep
tests all require a release to be state-neutral. Dropping in the commit keeps
that contract. It also means that sealed, released, restored, replayed and
forked runs all agree without any rule that depends on the release cut.

The row's acceptance holds a fortiori. After a release, the markers below the
watermark are gone, because they were gone before it.

## Persistence and replay

- **Formats.** No persisted shape changes. A watermarked kind's store holds
  fewer records, but each remaining record, key page and Patricia node encodes
  as before. `SNAPSHOT_FORMAT_VERSION` (9), `COMMITMENT_FORMAT_VERSION` (9),
  `PAGED_CHECKPOINT_FORMAT_VERSION` (7), `CHECKPOINT_JOURNAL_FORMAT_VERSION`
  (6) and `CONTINUATION_CHECKPOINT_FORMAT_VERSION` (4) are unchanged. The
  brief expected a bump; see Decisions.
- **Semantic hashes.** A plugin that declares `Watermarked` changes its
  schema's encoding (the field appears). Its registration hash therefore
  moves, and so does that plugin's semantic hash, which is the plugin's own
  constant. No existing Canwu plugin opts in, so no Canwu semantic hash moves.
  A boundary system that lists `creates` adds the field to its contract's
  encoding in the plugin descriptor; a contract with no `creates` encodes
  as in 0.30.0.
- **Continuation restore.** The count check
  (`current_record_versions.len() == domain_records.len()`) holds, because
  the commit removes a dropped record from the store and from the
  current-version index together (`release_domain_record_markers`).
- **Validation audit** (`validate_boundary_records`). The backward walk from
  the final store accepts an absent record where the boundary change was a
  `Deleted` of a watermarked kind. It restores a dropped marker of the initial
  scenario before it compares with the manifest-bound initial records. The
  forward replay uses the same `apply_mutation_bundle`, so it drops the same
  markers.
- **Maintenance.** Owner-authorized maintenance commits use the same bundle
  code. They release markers and pins on the same path as boundary commits.
- **A fork made before** a drop keeps the marker. A fork shares nothing
  mutable with its parent. A fork made after it does not see the marker.
  Both forks see the same watermark, because the greatest id is never
  dropped.

## Alternatives rejected

- **Drop at release.** This breaks release neutrality; see above.
- **A persisted per-kind watermark** (a counter in the state or the
  metadata). It would need a new field in the snapshot, commitment and
  continuation formats, and the greatest id already determines it. The cost
  of keeping the greatest id is one marker per kind.
- **A declared numeric suffix.** It needs a parser in the kernel and a second
  order beside the store's key order. The fixed-width rule asks the host for
  the same thing without either.
- **Entity kinds.** Entity identity checks (ingress affected lists, holders,
  `DomainRecordHistory`) run without schema access, so a dropped entity
  record would read as never existing. That is excluded until a downstream
  needs it.
- **Drop before validation.** Validation then sees a different store from the
  one a non-watermarked kind sees. Dropping after validation keeps every
  refusal and error code identical to today's marker semantics.

## Known limits

- A tombstone of a watermarked kind that is in the initial scenario and is
  not the kind's greatest id stays until a bundle deletes or passes it.
  Only records a bundle deleted, or a create passed, leave.
- An id below the watermark that was never used is refused like a released
  one. Minting must be monotone.
- A plugin that proposes a create below the watermark without first reading
  `domain_record_watermark` fails its boundary, as a duplicate create does
  today.
- A system that creates a watermarked kind must list it in `creates`. A
  plugin that opts a kind in without doing so registers, and its first
  create fails the boundary with `UndeclaredStateWrite`.
- Registration refuses creates from two write stages even where they would
  commit in one bundle (writers in different phases that all use
  `NextBoundary` commit together at Deferred, sorted by target). Use one
  creating system.
- The audit's re-insert of an initial-scenario marker that a later create
  passes is untested: no test starts from a scenario that holds a marker of
  a watermarked kind.
- The restore-time call of the registration check is reachable only from a
  crafted plugin descriptor and is untested.
- The watermark has no trusted-host read on `Canwu`/`CompactedCanwu`.
  `domain_records_of_kind` gives the greatest live or marked id as its last
  item.

## Acceptance mapping

`crates/api/canwu-api/tests/gap_g137_watermarked_record_identities.rs`:

- `watermarked_markers_leave_and_released_ids_stay_refused` runs an unsealed
  run, a `CompactedCanwu` that releases every fourth boundary (and on day 10),
  and a `CompactedCanwu` restored from the releasing run's continuation
  checkpoint after the day-10 release, all in lockstep. It checks:
  - equal checkpoint and state hashes on every day;
  - at most one ledger marker;
  - the watermark marker's survival and its drop by a greater create;
  - every plain (non-opt-in) marker kept;
  - at day 12, the plugin's recorded refusal of ledger id 3 (below the
    watermark) and plain id 3 (marked), on all three runs including the
    restored one, while the fresh ledger id 10 is created;
  - a knowledge note about the dropped first entry still read, after the
    restore too;
  - a full snapshot of the unsealed run reloading with the same hash, which
    passes the validation audit.
- `a_create_of_a_released_identity_is_refused` releases after every boundary,
  then forces a create of id 3 at day 12. The boundary fails with
  `DomainRecordIdentityBelowWatermark` for the watermarked kind and
  `DuplicateDomainRecord` for the plain kind, and the run's hashes do not
  change.
- `a_create_below_a_watermark_held_by_a_marker_is_refused`: while the ledger
  holds only the marker of its greatest entry, a create below it fails with
  `DomainRecordIdentityBelowWatermark`.
- `after_a_release_markers_below_the_watermark_are_gone_and_released_ids_stay_refused`
  (CM Design's named test, the row's acceptance): releasing after every
  boundary, no marker sits below the watermark after any release, and a
  create of a released id is refused.
- `a_watermarked_kind_created_in_two_stages_is_refused_at_registration`:
  creating systems in phases 7 and 12, with the schema registered before
  and after them; both orders fail with `InvalidPluginRegistration` naming
  the kind and both create stages.
- `a_kind_created_in_phase_7_and_swept_in_phase_12_drops_its_markers`: a
  phase-7 creator and a phase-12 sweep that deletes, in both registration
  orders. Checks the held ids and markers every day (deletes below the
  watermark in the boundary that creates past it, a retirement and its
  deletion in other stages, the greatest entry's marker, its drop by a
  greater create) and a full snapshot audit.
- `an_undeclared_create_of_a_watermarked_kind_fails_the_boundary`: a sweep
  that writes the kind but does not list it in `creates` fails the boundary
  with `UndeclaredStateWrite` when it creates.

`crates/runtime/canwu-sim/tests/gap_g137_watermarked_maintenance.rs`:

- `owner_authorized_maintenance_drops_a_marker_below_the_watermark_and_restores`:
  owner-authorized maintenance deletes and drops a marker below the
  watermark, and the run restores.

The tests compile under `clippy --all-targets -D warnings`. Per the package
rules, they were not run.
