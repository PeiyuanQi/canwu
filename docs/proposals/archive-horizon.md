# Archive horizon (G-138) — design, revision 3

Status: step A built (uncommitted, untested by its author) after design
review round 2 (`run-next/reviews/g138-design-r2.md`, verdict "build after
changes") and CM Design's rulings on it (F2, F3, F4 (a), F6 "chunk it", F7).
Revision 2 answered round 1; §9 maps each round-2 finding to this text, and
§10 keeps the round-1 map.

**Delivery: split** (accepted by the integrator):

- **0.31.0, step A:** the `CompactedCanwu` manifest, the sweep rules, and
  horizons for the production and fiscal archives. These need no filter and no
  carry.
- **Follow-up, step B:** the resource horizon. It needs a resource format
  change, a filter that records request digests, and a hook through which
  reader plugins declare their back-references. Each needs a review of its
  own.

## Problem

Downstream gap G-138 (High), verbatim:

> The archive store only grows: about 3.57 MB a month, 13,000 objects and
> 30.4 MB at month 14 of 0.155.0's exit bench (T1), at 0.24.0 and 0.27.0
> alike. **Contract:** the archive store gets a horizon: terminal objects older
> than it leave, and duplicate-key checks are kept by a compact filter or an
> epoch. **Acceptance (Canwu test):** past the horizon the store levels off on
> a long run, and a duplicate key behind the horizon is still refused.

Severity, from the row: about 4.3 GB a century, against the downstream's 6 GB
memory line and 1 GB save.

The downstream:

- runs on `CompactedCanwu` and saves only continuation checkpoints;
- seals and releases evidence at save points;
- runs the resource, production and fiscal archives, but not the decision
  archive (G-136).

CM Design's conditions:

- The horizon levels off the store on `CompactedCanwu`.
- If it needs `archive_reachability_manifest` there, G-138 adds it with a
  proof covering every queued commit on sealed and released runs.
- The long-run acceptance test runs on `CompactedCanwu`.

CM Design's answers (Q1-Q6, then R1-R8):

- **Q1, superseded pages.** The host deletes superseded lookup pages (CM F372).
- **Q2, filter.** An exact digest set.
- **Q3, restore points.** Only the latest save lineage restores after a sweep.
- **Q4, forks.** No fork is kept across a sweep.
- **Q5, production restore audit.** Accepted at first, but superseded by the
  R2 carry rule in §4.
- **Q6, horizon age.** A host-set plugin limit, never hard-coded. `None` is
  byte-identical to 0.30.0.
- **R1, dating.** A format change is fine. Undated commits are dated at
  activation.
- **R2, carry.** Everything a live object points at is carried until its
  holder closes.
- **R3, marking.** Lookup pages are marked only for the head, queued commits
  and handles.
- **R4, filter content.** The request digest and an applied flag, for
  `Outcome` and `Loss` keys only.
- **R7, sweep timing.** The mark set is built at the latest durable save.
- **R8, opt-in.** Only new campaigns opt in.

## 1. Where the bytes go, and what "levels off" means

Measured per archived record (`resource-archive-lookup-and-volume.md:444-462`;
`production-archive-volume.md:119`, `:418-420`;
`world-scale-fiscal.md:1404-1417`; the review checked the arithmetic):

| Archive | Written per record | Reachable from the head | Superseded share |
|---|---|---|---|
| Resource, commits of 27 | 2.7 KB lookup + 1.1 KB blob/pages | ~0.2 KB lookup + 1.1 KB | ~66 % |
| Resource, commits of 4,096 | 0.8 KB + 1.1 KB | ~0.2 KB + 1.1 KB | ~32 % |
| Production, one-record commits | 2.6-4.1 KB lookup + ~13 KB record | ~0.2 KB + ~13 KB | small |
| Fiscal, commits of 4,096 | ~0.8 KB lookup + the book | ~0.2 KB + the book | ~10-30 % |

Superseded pages are about a third to two thirds of the resource bytes. CM
removes them today on the host side (F372, Q1). What remains still grows with
the run, so a horizon is needed. CM's F372 split by archive decides how much
of T1 each step removes. If production and fiscal are most of T1, as their
record sizes suggest, step A removes most of the slope.

**"Levels off" in bytes**, with a horizon age of `H` and `r` records a month
per archive. The steady store is:

- the **window**, the objects of the commits from the base on: about
  `H × r × (reachable bytes per record)`;
- the **lookup pages** of the head, queued and handle indexes, which cover the
  window only;
- **step B only, resource:** the filter, about 55 B per `Outcome` or `Loss`
  key behind the horizon. It is the only part that still grows. At
  `r = 1,000` it grows about 55 KB a month at most, less because only some
  records are outcomes or losses. Each monthly advance also rewrites about
  1 MB of filter leaves at 10^6 keys (about 1,000 random keys over at least
  1,000 leaves). The next sweep removes those as superseded, so the transient
  is bounded by one advance.

The acceptance bound:

- **Step A** (production and fiscal): after each sweep the store holds
  exactly the window: its directories, their blobs and pages, and the pages
  of the head's lookup index (A1). The number of lookup pages follows the
  trie's shape over the window's keys, so it is not bounded by a percentage;
  the store's bytes stay within half again of their value at the first sweep
  whose window holds only commits made under the horizon. Between a horizon
  commit and the next sweep the store carries one extra window index of
  lookup pages (the old head's), about 0.48 pages per window record (F6).
- **Step B** (resource): monthly growth after the horizon is at most 5 % of
  the monthly growth before it, filter churn included.

## 2. Unit, owner, time source, and opt-in (R1, R5, R8, F5, F12)

- **Owner.** The host, per archive root, through a horizon commit (§3).
- **Opt-in at activation only (R8; CM Design).** Production's
  `ProductionLimitsV1` and fiscal's `FiscalRoot` gain
  `archive_horizon_min_age: Option<SimDuration>` (fiscal has no limits
  struct, F5; the field sits in the root record the host activates, is
  validated positive there, and no fiscal action changes it). With `None`,
  the default, every root and object encodes byte for byte as in 0.30.0.
- **Time source: commit stamps from engine state (R1, F5).** While the limit
  is set, the boundary that applies a commit stamps it with its own
  `context.at` in the root's `commit_stamps: BTreeMap<revision, {at,
  directory_root}>`. No host-supplied dating instant exists; revision 2's
  `archive_horizon_dated_from` is dropped.
- **Stamp granularity (F12).** A commit is stamped only when the root has no
  stamp or it settles at least `max(1 minute, min_age / 64)` after the newest
  stamp (`ARCHIVE_HORIZON_STAMPS_PER_AGE` = 64). A horizon drops the stamps
  behind its base. So a root holds about 64 stamps per minimum age since its
  last horizon (each about 100 B), whatever the commit rate; a host that
  stops advancing grows the map by 64 entries per minimum age, not per
  commit.
- **Base rule (R5, F8).** The host passes `now`; the commit computes
  `before = now − min_age`. The **base** is the newest stamped commit, at or
  after the current base, that settled before `before`. Every commit behind
  it settled no later than it, and every record closes no later than the
  commit that archives it settles, so nothing newer than `before` leaves. The
  base itself stays: in a dense archive it settled at most about one stamp
  interval before `before`; in a sparse one it may have settled much earlier,
  and the window then reaches back that far. In one sentence: the base is
  the newest commit stamped before `before`; the window holds it and every
  later commit. It is at most the head before the horizon commit, never the horizon
  commit itself: a sparse archive keeps its newest old commit (F8). A horizon
  whose base would not move past the current one is refused
  (`archive_horizon_unmoved`).
- **Unstamped commits (F5).** A root activated with an archive head (a
  migration) has unstamped commits. They leave only behind a stamped base,
  so a migrated chain is never old on its first day. State validation
  refuses stamps or a horizon without the limit, a stamp past the head,
  stamps out of time order, a first stamp key of 0, and a horizon whose base
  is not its first stamp (or whose root or time disagrees), is not below the
  head, or has a later stamp before its `before` (code review C9). It cannot refuse a new root that brings
  its own consistent stamps: activation also runs at every restore, and a
  record does not say which it is (Decision 3).
- **Relation to `release_evidence`.** A horizon commit changes only plugin
  state, as any archive commit does, so a release stays state-neutral (G-119).
  History is given up by the sweep (§6), not by the commit.

## 3. Step A: production and fiscal

No boundary reads either archive, and no other crate's `src/` calls either
lookup (r2 checked every reader). Fiscal refuses its duplicates by
watermarks, which only `apply` raises. So step A needs **no filter and no
carry**.

- **Formats (F1).** Each archive keeps its own horizon struct (F2: step B
  adds fields to resource's only):
  - `ProductionArchiveHorizonV1` / `FiscalArchiveHorizonV1 { before,
    base_root, base_revision }`;
  - the root's archive head gains `horizon` (the head directory's) and
    `commit_stamps`;
  - every directory from the first horizon on carries `horizon`, copied
    forward unchanged by later commits;
  - `VerifiedProductionArchiveCommitV1` / `VerifiedFiscalArchiveCommitV1`
    gain `horizon` (ingress payload).

  All are omitted while `None` or empty. `base_record_count` is not kept
  (F13): the walkers count commits from the base, not records behind it.
- **What `apply` checks in state (F1).** A commit applies when its source
  root matches (as today) and its horizon is due: either it equals the
  head's (carried forward), or it is new and the limit is set, no retention
  handle or stale receipt is open, `before + min_age ≤ context.at`, and the
  horizon the root computes from its own stamps for `before` equals the
  commit's, `base_root` included. Otherwise the commit is `RejectedStale`, a
  terminal no-op. Nothing is taken on the enqueue's word except the lookup
  index, as today.
- **Lookup index and its cost (F6).** The horizon commit rebuilds the index
  over the window (base to head, newest record of a key wins) plus its own
  entries. Production reads each window commit's membership pages only
  (about 0.2 KB per record, authenticated by content id and bound to the
  directory's blob list), not its blobs. The new index is about 0.48 pages
  per window record. `store_and_verify` keeps the batch budgets
  (`MAX_ARCHIVE_OBJECTS_PER_BATCH` 8,192 objects, 64 MiB) for the commit's
  own blobs, pages and directory, and writes the lookup pages after them **in
  chunks within the same budgets**, each chunk read back before the next, the
  directory last. The window has no cap; memory and time are linear in it
  (about 20 MB at 40,000 records), and prepare and the canonical enqueue
  check each rebuild it once. Fiscal has no batch budget; its rebuild cost is
  stated in its rustdoc. `superseded_lookup_pages` lists every page of the
  previous index the new one does not reach.
- **Enqueue (R6, F13).** The public prepares take `now`:
  `ProductionState::prepare_production_archive_horizon(n, store, now)` and
  `prepare_fiscal_archive_horizon(runtime, n, store, now)`. The canonical
  enqueue check recomputes a horizon batch with the internal `before` form,
  using the `before` its directory records.
- **Receipt-only fiscal horizon (F9).** A fiscal horizon may select no book
  (book limit 0): it archives the previous receipt only, so an unsealed
  first book never blocks it.
- **Refused while a handle is open (R3, F9).** Prepare refuses
  (`archive_horizon_blocked`) while the root holds a retention handle or a
  stale receipt; apply checks it again. The apply-time half cannot be reached
  through public paths (every event that adds a handle also moves the source
  root), so it is a defence, not tested (A7). A batch prepared beside the
  horizon from the same root and settled stale after it leaves a handle; its
  directory stays marked until the host acknowledges it, and walks from it
  stop at the root's base like every walk.
- **Host procedure per root (F9).** Stop queuing that archive's commits;
  finalize every handle; let one boundary settle the acknowledgements;
  prepare and queue the horizon commit alone; finalize its handle. Gameplay
  never adds a handle, so a horizon waits at most for the host's own commits.
- **Walkers stop at the base (R6).** Production: `validate_production_archive`
  (the head directory's horizon must equal the root's; the chain closes when
  it reaches the base and `directories == committed − base_revision + 1`),
  `reachable_production_archive_objects` and the participant (stops = each
  root's base). Fiscal: `audit_fiscal_archive`,
  `reachable_fiscal_archive_objects` and its participant. Under the opt-in, a
  walker that meets a missing chain directory fails with
  `ArchiveBehindHorizon` (it cannot see the floor, so this also names store
  damage); the exact answer is the restore check (§6).
- **Host lookups (R10, F2, F11; CM Design).** `archived_production_terminal_record(state,
  store, key)` and `archived_fiscal_record(state, store, key)` return
  `canwu_api::ArchivedRecordV1<T>`:

  ```rust
  pub enum ArchivedRecordV1<T, B = ArchiveBehindHorizonV1> {
      Found(T),          // in the window (base..head)
      BehindHorizon(B),  // a horizon applied and the key is not in the window:
                         // archived before the base, or never; "not available"
      Absent,            // never archived; exact, given only while no horizon applied
  }
  #[non_exhaustive]
  pub struct ArchiveBehindHorizonV1 { pub before: SimTime, pub base_revision: u64 }
  ```

  Step A keeps no filter, so `BehindHorizon` cannot tell aged-out from
  never-archived; CM reads it as "not available". G-140's resource answer
  `BehindHorizon { request_digest, applied }` takes the same enum with its
  own `B`, or adds a field to the non-exhaustive payload, so neither changes
  a production or fiscal caller's signature. Breaking callers inside Canwu
  (updated): `canwu-ming-fiscal-reference/tests/archive_century.rs`,
  production `tests/production_archive_volume.rs` and
  `tests/production_scope_roots.rs`, fiscal `tests/fiscal_archive_lifetime.rs`,
  `fiscal_cycle_archive.rs` and `fiscal_settled_executions.rs`. Downstream:
  CM's host lookups, and CM must confirm none of its plugins read either
  archive (R2).
- **Line and cut (G-140 D8).** Step A cuts in the commit that draws its
  line. It is immune to the same-boundary pin race D8 closes: no boundary,
  admission or plugin reads either archive, so there is no pin and no
  refusal the line could govern. A host lookup reads a state's head index,
  and the sweep keeps every object the latest durable save and the live run
  read (§6), so a lookup on either never meets a cut object.
- **Duplicates behind the horizon.** Fiscal: unchanged, through its
  watermarks (`FISCAL_CYCLE_ARCHIVED`, the office watermark included). A
  horizon commit changes no ledger, office or watermark beyond what an
  ordinary commit of the same selection changes. Production: unchanged; its
  receipt identities come from a counter in state, so they stay unique after
  the archived ones leave.
- **Lookup-page marking with a horizon (R3).** The participant marks lookup
  pages only for the head index, queued commits and unacknowledged handles;
  window directories get no lookup marks. Without a horizon, marking is
  unchanged.
- **Agreement with F372 (F4 (a); CM Design).** The engine's rule is the
  target, and CM's F372 adopts it: on finalizing an applied batch the host
  deletes its `superseded_lookup_pages`; on finalizing a `RejectedStale` or
  `Abandoned` batch it deletes that batch's lookup pages minus
  `live_*_archive_lookup_pages(head, queued)`. By induction the host then
  keeps exactly the head index plus the pages of batches not yet finalized,
  which is the engine's lookup mark set once every handle is finalized. A4
  checks it byte for byte with a stale and an abandoned batch and a horizon.

## 4. Step B: resource (follow-up)

Resource records carry no time (RES `archive.rs:109-118`, `145-149`). Several
boundaries read the archive, and other plugins and the host hold references
into it. Step B adds the following.

- **Time source (R1).** The §2 stamps and dating. This is a resource root
  format change.
- **Commit shape (R6).** As in §3, plus a `carried` list of archived records,
  separate from `selected`. `apply_archive_commit` checks `selected` against
  hot candidates as today and checks `carried` against the pin set (below).
  `VerifiedResourceArchiveCommitV1` gains `carried` and `horizon`. Its own
  canonical enqueue check recomputes prepare with the recorded `before` and
  the pin set.
- **Filter (R4; CM Design).** Only `Outcome` and `Loss` keys are filtered;
  no path reads `Demand`, `Consumption` or similar ids from the archive. An
  entry is (key digest 128 bits, request digest 64 bits, applied flag), about
  55 B in JSON pages of at most 4 KiB. Each duplicate site then keeps today's
  answer exactly; only the outcome payload is gone:
  - `operation_key_holder` (RES `plugin.rs:461-490`) still separates this
    request's re-send (a no-op) from another request (`OperationKeyTaken`).
    That covers command admission (`:1179`), `operation_key_is_free`
    (`:1645-1661`), credit batches (`:2404-2418`, all or none, unchanged) and
    expiries (`:3169-3176`).
  - `lease_identity_refusal` (`:503-519`) refuses only when the sibling was
    applied.
  - `loss_identity_refusal` (`:614-636`) refuses on membership.

  The two `u64` watermarks are dropped (R10). Their sequences are minted by
  the engine and guard no refusal. The `operation_key_behind_archive_horizon`
  skip reason is dropped as well.
- **Lookups (R10).** `archived_resource_terminal_record` and
  `archived_resource_operation_outcome` return step A's
  `ArchivedRecordV1<T, B>` with resource's own behind-payload
  (`{ request_digest, applied }`, G-140 §6).
  This is a breaking change. Every caller decides what the new answer means:
  production, `canwu-economy-reference` (`plugin.rs:933`, `1632`,
  `2300-2349`), `canwu-force-supply-reference` (`query.rs:309-338`) and
  downstream plugins. The hashes of the reference integrations that read it
  move.
- **Carry by declared back-references (R2; CM Design).** The carry set is
  everything a live object still points at, kept until its holder closes,
  however old.
  - A new kernel registry, `register_archive_pin_participant(namespace,
    handler)`, is registered like the reachability participant. Its handler is
    `fn(&SimulationView, &mut ArchivePins) -> Result<(), CanwuError>` and runs
    with the registering plugin's own read view. It names the archived keys
    the plugin's live objects still point at.
  - `SimulationView::archive_pins(namespace)` runs every registered handler.
    The resource system calls it in the boundary that applies a horizon
    commit. A commit whose `carried` list misses a pinned key behind the base
    is `RejectedStale`. The carry is therefore checked in state.
  - `CompactedCanwu::archive_pins(namespace)` lets the host prepare the same
    list.
  - A carried record is re-archived into the horizon commit's blob, so it sits
    in the window. It is carried again at each later advance until no pin
    names it.

  Pins Canwu registers:

  - **Production**:
    - the inputs (consumption and outcome) and continuation witnesses of every
      running facility project and hot execution (PRD `query.rs:541-656`,
      `153-165`, `plugin.rs:2548-2575`);
    - every ended participant whose acknowledgement is pending (PRD
      `plugin.rs:760`, `1503`, `4106`, `4138`);
    - the inputs of witness creation (`plugin.rs:2561`).
  - **The economy and force-supply references:** the records their restore
    and boundary reads name.

  CM registers its own plugins' pins (adoption brief).

  Witnesses also need the base: a witness pins its directory, and a horizon
  is refused while a pinned directory would fall behind the base.
- **Walkers that stop at the base (R6):**
  - `validate_resource_archive_store` (RES `archive.rs:2570`);
  - `authenticate_reachable_resource_archive_directory` (`:2687`);
  - the resource participant (RES `plugin.rs:664`);
  - production's `resource_archive_chain_counts` (PRD `query.rs:682-720`).
- **Marking and F372 agreement:** as in §3.

## 5. Host API, formats, hashes

- **Host API, step A (built):**
  - `CompactedCanwu::archive_reachability_manifest(retained_checkpoints,
    page_retention, decision_provider, plugin_provider)` and
    `impl DecisionArchiveProvider for ()`;
  - `ProductionState::prepare_production_archive_horizon(n, store, now)` and
    `prepare_fiscal_archive_horizon(runtime, n, store, now)`;
  - `canwu_api::{ArchivedRecordV1, ArchiveBehindHorizonV1}` and the two
    lookups returning them (§3);
  - the sweep helper `canwu_api::archive_sweep_keep_set(manifest, handles)`
    over the kernel-level `ArchiveSweepHandle { phase, objects }` (F7), with
    `sweep_handle()` on each plugin's retention handle;
  - the floor: `canwu_api::ArchiveSweepFloorV1`,
    `production_archive_sweep_floor(run)` / `fiscal_archive_sweep_floor(run)`,
    `production_archive_floor_key(scope)` (`canwu.production[/<scope>]`) and
    `fiscal_archive_floor_key()` (`canwu-fiscal/archive`, one fiscal head);
  - the restore checks `check_production_archive_restore(run, store, floor)`
    and `check_fiscal_archive_restore(run, store, floor)`, generic over
    `CanwuRun`, so they run on `CompactedCanwu` (F3);
  - `ErrorCode::ArchiveBehindHorizon` (`"archive_behind_horizon"`).
- **Kernel formats unchanged:** SNAPSHOT 9, COMMITMENT 9, PAGED 7,
  CHECKPOINT_JOURNAL 6, CONTINUATION 4. Plugin roots, plugin store objects,
  the verified-commit ingress payloads and the error-code list change.
- **Plugin formats, step A:** limits/root `archive_horizon_min_age`; archive
  head `horizon` and `commit_stamps`; directory `horizon`; verified commit
  `horizon`. All omitted when absent or empty, so a run without the limit
  encodes as in 0.30.0 (A6).
- **Semantic hashes.** Step A: production and fiscal move. Step B: resource,
  `canwu-economy-reference` and `canwu-force-supply-reference` move (R10).

## 6. The sweep, `CompactedCanwu`, restore, and data-loss guards (R7, R11, F3, F7)

- **`CompactedCanwu::archive_reachability_manifest`.** Same signature as
  `Canwu`'s; delegates to `Simulation::archive_reachability_manifest`. Proof
  that it covers every queued commit on sealed and released runs:
  1. A queued commit is a pending plugin ingress record with
     `archive_retention`. The manifest marks the retention of every pending
     record in `ingress_records()` (SIM `persistence.rs:4900-4928`).
  2. `ingress_records()` is the pinned ingress followed by the retained
     ingress (SIM `state.rs:829-836`).
  3. A seal and a release both run `drop_settled_evidence`, which sets
     `pinned = settled.pins` (SIM `persistence.rs:4033`). The closure pins
     every `pending_ingress` id, with its whole record, or fails with
     `ArchiveNotReady` (SIM `continuation.rs:157-170`, `328-333`).
  4. Settled, unacknowledged commits are handles in the plugin roots, which
     the participants read from state.
  5. Decision commits are maintenance ingress (`decision.rs:464-512`).
  6. A release drops the segment headers.
- **What the providers serve.** `plugin_provider` serves every object the
  participants mark. `decision_provider` serves one bucket page per bucket;
  `&()` serves none, enough only while the run has archived no decisions:
  once a decision bucket is committed, the manifest fails closed with it. A
  run that archives decisions (G-136) passes a provider that serves
  `load_decision_archive_bucket_page`. A continuation-only host passes `&[]`
  and `StatePageRetentionLedger::default()`.
- **Which state the mark set comes from (R7).** The latest durable save: the
  host builds that run's manifest when the save is written, keeps it, and
  merges in the live run's manifest before sweeping. A live fork reads
  objects neither names: the host releases every fork before it sweeps
  (Q4, CM's flow), or merges each live fork's manifest in and its floor
  into `lowest` (code review r2 C16).
- **The host's sweep procedure (F7), as the helper's rustdoc states it:**
  1. **Exclusion.** No archive prepare, `store_and_verify` or enqueue on the
     store from the moment the host lists the handles until the last
     delete. Object ids are content digests, so a write during the sweep can
     find an unmarked object already stored, skip it, and lose it.
  2. **Stuck handles.** Once no batch is in flight, the host finalizes as
     `Abandoned` every handle left `Prepared` or `Verified` by a failed
     `store_and_verify`, and every `DurableIngress` handle whose batch the
     run no longer holds as queued ingress; their objects are then unmarked
     unless something live names them.
  3. **Floor.** The sweep's floor is `ArchiveSweepFloorV1::lowest` of the
     durable save's floor (each plugin's floor call on the save's run, taken
     when the save is written and kept beside its manifest) and the live
     run's floor: the merged manifest keeps every chain down to the lowest
     base. Merge it into the kept store floor and write that durably, before
     anything is deleted. Never use the live run's floor alone or the higher
     of the two: a live horizon drawn after the save would refuse the save
     (code review C3).
  4. **Keep set and delete.** `archive_sweep_keep_set(manifest, handles)`
     refuses (`ArchiveNotReady`) while any handle is `Prepared` or
     `Verified`; otherwise it returns the manifest's plugin objects plus every
     object a `DurableIngress` handle names. Delete, in the namespace of each
     registered archive plugin and in no other, every object not in it.
- **What the sweep does not cover (cross-package review X2).** The keep set
  names plugin archive objects only. Decision blobs, decision bucket pages,
  state pages, and evidence segments are outside this procedure, even when
  the host keeps them in the same store as the plugin archives: the host
  keeps them all, or, if it collects them, keeps every id in the manifest's
  `decision_blob_ids`, `state_page_ids` (decision bucket pages included),
  and `evidence_segment_ids`, with the manifest built from every checkpoint
  the host retains and its page-retention ledger. A manifest built with `&[]`
  and `StatePageRetentionLedger::default()` names only decision bucket pages
  and the run's own archived segments, so a host that builds it so collects
  no other state page or evidence segment by it. Once the run has archived
  decisions, it builds the manifest with a decision provider that serves
  `load_decision_archive_bucket_page`. The helper's rustdoc states the same
  rule in step 4.
- **The floor (F3, F7).** A host-kept value, not a store object, so content
  addressing is untouched (F7 point 4): per archive root, the base revision
  below which a sweep may have deleted. The store floor only rises (`merge`),
  and is written before deleting, so a crash mid-sweep leaves a floor at or
  above what is gone. The runs of one sweep combine the other way
  (`lowest`).
- **Typed error at load (R11, F3).** The restore checks compare the save's
  own base (its horizon's `base_revision`, else 1) with the floor: above it,
  the load fails with `ArchiveBehindHorizon`, naming both revisions; else
  they load the head directory and, under a horizon, the base directory, and
  a missing or forged one fails as an unreadable archive object. They also
  load the head directory's lookup root page (code review C2): a sweep keeps
  the index of the newest head it was given only, so an earlier autosave
  with the same base but an older head has lost its index; when that page
  is missing and the floor for the root is above 1, the load fails with
  `ArchiveBehindHorizon`, naming the save's head revision. The same holds
  for a swept head or base directory (a save from a branch the host no
  longer lists) and for the directory of a pending retention handle (a save
  holding a stale handle the durable save acknowledged): each check also
  loads every pending handle's directory (code review r2 C15). At most
  three objects per root plus one per pending handle, so CM runs them on
  every load. Last month's save, whose head is in today's window but whose
  base is older than today's floor, is refused at load (A5), and so is an
  older autosave of the current lineage.
- **Which indexes a sweep keeps (code review C7).** Whether a walk drops
  window indexes depends on the applied horizon of the production or fiscal
  root that names its start, not on the directory it starts at; a queued
  commit no root names is under a horizon only when its directory carries
  the applied one. Walks from roots without a horizon run first, so the
  marking does not depend on directory-id order, and a run without an
  applied horizon (one whose first horizon commit is queued included) marks
  exactly as 0.30.0. The full audits stay `validate_production_archive` and
  `audit_fiscal_archive`.
- **Restore from an older save, and forks.** Q3 and Q4 are unchanged: only
  the latest save lineage restores after a sweep, and CM releases its forks
  before it sweeps.

## 7. Tests (named; compile-only per the rules)

**Step A, 0.31.0**, in `canwu-production/tests/gap_g138_production_archive_horizon.rs`
and `canwu-fiscal/tests/gap_g138_fiscal_archive_horizon.rs`. Sweeps go through
the §6 keep set; each copy of a run has its own store.

- **A1 `the_archive_store_levels_off_past_the_horizon`** (both). Constant
  record rate; a batch settled stale and acknowledged late before the first
  horizon; a horizon every round with a sweep. The bound is on measured
  values: after every sweep the store holds exactly the window's
  directories, their blobs, membership and temporal pages, and the pages
  reachable from the head's lookup root (no count bound on lookup pages,
  whose number follows the trie's shape); from the first sweep whose window
  holds only horizon-phase commits, the window keeps its length and bytes
  stay within half again of that sweep's (code review C1). Each round is
  three ordinary commits and a horizon commit, one minimum age, so every
  round's horizon moves the base (asserted; code review r2 C12: back-to-back
  horizon commits cannot move it).
- **A2.** Fiscal `a_duplicate_behind_the_horizon_is_still_refused`: ledger
  and office watermarks, and a cycle whose first book is behind the base and
  last book in the window completes its totals. Production
  `production_identities_behind_the_horizon_stay_unavailable_and_unique`:
  the lookup answers before and after a horizon, and receipt identities that
  never reuse a swept one (F10: it tests production).
- **A3 `the_manifest_covers_queued_commits_on_sealed_and_released_copies`**
  (both), with the `Prepared` and `Verified` refusals.
- **A4 `engine_marking_agrees_with_host_superseded_drops`** (both): the F372
  rule of §3 against the engine sweep, byte for byte, with a stale and an
  abandoned batch and a horizon.
- **A5 `a_restore_after_a_sweep_succeeds`** (both): last month's save is
  refused at load by the restore check; the latest loads and audits. With
  it: an earlier autosave with the same base and an older head is refused
  at the check (C2), and the newest save loads after a live horizon moved
  past its base, swept with the union of manifests and the lowest floor
  (C3). Production names: `an_autosave_with_an_older_head_is_refused_at_the_check`,
  `the_newest_save_loads_after_a_live_horizon_moved_past_its_base`; fiscal
  `an_autosave_with_an_older_head_is_refused_after_a_sweep`,
  `the_durable_save_restores_after_a_live_horizon_moves_the_base`. And a
  save holding a stale handle the durable save acknowledged is refused
  (C15): production
  `a_save_holding_a_stale_handle_the_durable_save_acknowledged_is_refused`;
  fiscal in the hand-back.
- **C7** production `a_queued_first_horizon_commit_drops_no_index`, fiscal
  `a_sweep_beside_a_queued_first_horizon_keeps_what_it_kept`: a sweep
  while a first horizon commit is queued keeps everything a sweep without it
  keeps.
- **C8 `lookup_pages_are_written_in_chunks_within_both_budgets`** and
  `a_failed_chunk_stops_the_write` (production unit tests, always run): the
  chunked lookup-page write with tiny budgets.
- **A6 `without_the_opt_in_nothing_changes`** (both). No test pins 0.30.0
  bytes of these objects, so A6 checks the encodings directly: no G-138 key
  in the root, archive head, limits, directories (or verified commit), an
  empty floor, `Absent` lookups.
- **A7 `a_horizon_is_refused_while_a_handle_is_open`** (both): empty,
  unmoved and blocked at prepare; a horizon not yet due at its boundary is
  stale. The apply-time handle check is dropped from the test (§3).
- **A8.** `a_migrated_head_leaves_only_behind_a_stamped_base` and
  `an_inconsistent_horizon_dating_is_refused` (both).
- **A9 `exact_replay_of_a_run_with_a_horizon_commit`** (production: snapshot
  restore and journal replay through the archive wrappers, and a compacted
  fork to the same checkpoint; fiscal: its own form).
- **F6 `a_horizon_over_a_40000_record_window_succeeds`** (production,
  `#[ignore]`, release-only like the repository's other scale probes): a
  window of 40,002 records whose rebuilt index exceeds one batch's object
  budget.
- **F8 `the_horizon_base_is_never_the_horizon_commit`** (both).
- **`a_batch_settled_stale_beside_a_horizon_is_kept_until_acknowledged`**
  (both).
- **Fiscal F9 `a_receipt_only_horizon_needs_no_books`.**

**Step B, follow-up (G-140):** B1-B6 as A1-A6 for resource; B7
`a_sibling_rejected_lease_start_is_still_admitted`; B8
`a_same_request_resend_behind_the_horizon_stays_a_no_op`; B9
`another_request_reusing_a_key_behind_the_horizon_is_refused`; B10
`a_long_facility_project_restores_across_a_sweep`; B11
`a_horizon_commit_missing_a_pin_is_stale`.

## 8. Known limits

- Only campaigns activated with the limit get a horizon (R8).
- `BehindHorizon` cannot tell aged-out from never-archived in step A.
- A new root that brings its own consistent stamps at activation is not
  refused (Decision 3). A forged but consistent root can claim old times for
  real stamps; the chain up to its newest forged stamp then leaves at the
  first horizon commit, old on day one. An inconsistent dating is refused,
  and a forged horizon whose chain does not close fails the archive audit.
  CM's campaigns start with an empty archive, so no stamp predates
  activation.
- Walkers other than the restore checks report any missing chain directory
  under the opt-in as `ArchiveBehindHorizon`, store damage included.
- Between a horizon commit and the next sweep the store holds two window
  indexes; a horizon commit costs memory and time linear in its window.
- After a sweep, only the latest save lineage restores (Q3).
- The sweep helper refuses only when the host passes its store's handles,
  and only the host can enforce the write exclusion.
- Production still applies re-sent operations again, as today.
- Before step B, the resource archive keeps today's growth, less F372's
  share. The decision archive and law have no horizon, and the sweep never
  deletes a decision blob or bucket page: a host that collects them keeps
  the manifest's `decision_blob_ids` and `state_page_ids` (§6).

## 9. Review findings (round 2): disposition

| Finding | Disposition | Where |
|---|---|---|
| F1 root and commit must carry the horizon | Taken: head `horizon`, verified commit `horizon`; the stamp map holds directory roots, so `apply` derives the whole horizon from state ("cheaper and fully checked" option). No `base_record_count` (F13). | §3 |
| F2 lookup meaning and shape | Taken, CM Design accepted: `ArchivedRecordV1<T, B = ArchiveBehindHorizonV1>` in canwu-api, `BehindHorizon` = "not available", `Absent` exact only before any horizon; non-exhaustive payload; per-archive horizon structs. The optional fiscal `Absent` for a book above both watermarks is not built. | §3 |
| F3 typed error rule, no compacted restore check | Taken: floor vs the save's own base; O(1) restore checks generic over `CanwuRun`; A5 restores last month's save. | §6 |
| F4 F372 agreement false | (a) by CM Design: F372 adopts the engine rule (stale and abandoned pages dropped on finalize); A4 compares byte for byte and can fail. | §3, §7 |
| F5 fiscal limits home, host dating | Taken: fiscal min age in `FiscalRoot`; dating from boundary stamps only; `dated_from` dropped; state validation of the dating; the activation-time refusal was dropped because activation also runs at restore (Decision 3). | §2 |
| F6 batch budget caps the window | Chunked (CM Design): lookup pages written in budget-sized chunks, window uncapped, rebuild from membership pages; release-only test at 40,002 records. The §1 transient restated. | §1, §3, §7 |
| F7 exclusion, orphans, handle type, floor addressing | Taken: procedure in the helper's rustdoc; kernel `ArchiveSweepHandle`; separate floor calls; the floor is a host-kept value, not a store object. | §6 |
| F8 self-base | Base is at most the previous head (newest stamp before `before`); tested. | §2, §7 |
| F9 host procedure, fiscal blocking | Procedure written; receipt-only fiscal horizon. | §3 |
| F10 tests | A1 measured bound with a stale batch and a late acknowledgement; A2 production tests production, fiscal adds the office watermark and a cycle across the base; A3 adds `Prepared`; A6 checks encodings (no 0.30.0 pins exist); A7 apply half dropped with its reason; added stale-beside, 40,000-record, self-base and receipt-only tests. | §7 |
| F11 callers and fiscal signature | Callers listed and updated; signature is `(state, store, key)`. | §3 |
| F12 stamp map size | Granularity of 1/64 of the minimum age; size stated. | §2 |
| F13 wording and signatures | Public `now` forms, internal `before` forms; the handle-refusal wording restated; `base_record_count` dropped. | §3 |
| G-140 D8 line then cut | Not adopted: step A has no reader the line could govern (§3). | §3 |

## 10. Review findings (round 1): disposition (kept)

| Finding | Disposition | Where |
|---|---|---|
| R1 no time in resource records | Taken. Commit stamps in a root window map, plus undated commits dated at activation (CM Design). The resource format change moves to step B. | §2, §4 |
| R2 back-references outside the root | Taken. A kernel pin-participant hook, the carry checked in the applying boundary, Canwu's pins listed, and CM's own plugins on CM. The step-1 Q5 membership audit is withdrawn. | §4 |
| R3 the sweep does not level off | Taken as (a). With a horizon, lookup marks only for the head, queued commits and handles. A horizon is refused while a handle is open. F372 agreement is proved and tested (A4). Filter churn is in the bound. | §1, §3 |
| R4 key-only filter | Taken. Outcome and Loss only, with request digest and applied flag. B7 and B8 test it. | §4 |
| R5 base drops newer records | Taken, by commit stamps: everything behind the base was stamped before `before`. | §2 |
| R6 commit path and walkers | Taken. The horizon is an ordinary commit with an extension, plus a `carried` list (B), its own enqueue check, the horizon carried in every directory, and every walker listed. | §3, §4 |
| R7 mark-set state and pre-enqueue | Taken. The mark set comes from the latest durable save (CM Design). The sweep helper refuses on `Prepared`/`Verified` handles. The engine cannot see them from run state, which is stated. | §6 |
| R8 opt-in for existing runs | Not taken, by CM Design's answer: limits are fixed at activation, and only new campaigns opt in. | §2 |
| R9 test gaps | Taken. A3-A9 and B7-B11. Separate stores per copy. The `LeaseReceipt` case is dropped. | §7 |
| R10 watermarks, lookup type, hashes | Taken. Watermarks dropped, lookup enums (breaking), and the reference integrations' hashes move in step B. | §3, §4, §5 |
| R11 typed error | Taken. The sweep-floor marker and `ErrorCode::ArchiveBehindHorizon`. | §6 |

## 11. Code review (round 1): disposition

| Finding | Disposition | Where |
|---|---|---|
| C1 A1 bound measures the trie | Taken: exact window contents after every sweep; a loose bytes bound only. | §1, §7 |
| C2 older autosave passes the check | Taken: the checks load the head's lookup root page; missing under a sweep is `ArchiveBehindHorizon`; tested. | §6, §7 |
| C3 floor of the R7 union | Taken: `ArchiveSweepFloorV1::lowest`; the save's floor is taken when the save is written; procedure step 3 restated; tested. | §6, §7 |
| C4 harness | Taken: `.as_found().is_some()`. | — |
| C5 base rule wording | Taken in the three rustdocs and §2. | §2 |
| C6 versioning and architecture text | Listed for the integrator in the hand-back. | — |
| C7 marking by id order | Taken: the flag comes from the owning root's applied horizon; non-horizon walks first; tested. | §6, §7 |
| C8 chunked write untested | Taken: `write_lookup_pages_in_chunks` with unit tests at tiny budgets. The 40,002-record probe stays `#[ignore]` and was not run (package rules). | §7 |
| C9 dating validation | Taken: first stamp key, base below the head, later stamps at or after `before`. | §2 |
| C10 fiscal receipt-only canonical check | Taken: `book_limit.max(1)` in that arm. | — |
| C11 nits | Taken: doc placement, the manifest rustdoc, fiscal head-horizon comparison and membership positions; the decision `()` provider doc is a G-136 merge item. | — |

## 12. Code review (round 2): disposition

| Finding | Disposition | Where |
|---|---|---|
| C12 production A1 cannot move the base | Taken: rounds of three ordinary commits and a horizon commit; budget 600; the base is asserted to move each round; reference round 1. | §7 |
| C13 fiscal A6 root allow-list | Taken: the root is checked for G-138's key only; "byte for byte as in 0.30.0" reworded to "adds no key". | §7 |
| C14 fiscal version and hash | Integrator (G-124's `0.8.0-experimental`, one combined hash). | — |
| C15 typed refusal outside the latest lineage | Taken in code: a swept head, base, head index or pending handle directory is `ArchiveBehindHorizon` when the floor is above 1; tested. | §6, §7 |
| C16 C6 text gaps | Completed in the hand-back; forks in §6 and the keep-set rustdoc. | §6 |
| C17 nits | Taken. | — |

