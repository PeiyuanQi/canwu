# Resource archive horizon (G-140, G-138 step B): design, revision 8, built

**Status.** Design revision 8. It answers design review r7 (`run-next/reviews/g140-design-r7.md`, "build after
changes": B11-B14 closed, the figures hold with the prune budgeted per step) and the "Design revision 8" list in
`run-next/fixes/g140.md`, with CM Design's throughput ruling. **Built** in the G-140 code phase, with review r8's
S39 and N30-N34 folded into the text below and the build's notes in §24. §23 maps each r7 finding to this
text; §22 to §17 keep the earlier tables.

**0.34.0 (hardening items H1 and H2).** What the step budget's byte limits charge changes: `max_read_bytes` also
bounds the enqueue's read-back, and `max_write_bytes` is charged the encoded size computed from the index. The
contract is `resource-archive-step-estimate.md`. The sentences of this text that it replaces are marked "0.34.0"
where they stand: §5's bound and stated limit, §13, D43, and §24's step budget and estimate. The stated limit is
given for the 0.34.0 candidate in §5, with first misses in §3 of the step estimate proposal.

What changed from revision 7, in short:

- **B15.** An entry without `r` (a root activated with an archive head) reads as revision `F − 1` everywhere: `R`,
  source order, the pin check, lookups, the prune and the audit. The "nothing" cut is revision 1. A close that does
  not move the cut opens no prune pass. Test 30 adds a checked restore before the first moving cut, lookups after
  each no-move close, and a pinned pre-activation record carried (§3, §5, §7, §11, D38).
- **S33.** Apply step 2 lets a prune-only step through; a commit with neither an advance nor a pass open is
  `PruneMisplaced` (§5, D39).
- **S34.** `resource_archive_horizon(run)`, a targeted read of the live root, tells the host whether a pass or an
  advance is open; the prepare returns `Ok(None)` when nothing is due (§5, D40).
- **S35.** Test 30's cross-run oracle stops at the first cutting advance and compares answers and the filter, not
  lookup roots; the exact audit checks canonical deletion inside the run (§11, D42).
- **S36.** The audit tolerates stale entries only beyond the open pass's cursor; with no pass open it is 0.30.0's
  exact audit (§7, D41).
- **S37.** The first-month 2.3 % / 4.5 % carry two conditions: the pass ends before the save, and each cut removes
  whole months. A host that always saves before the pass ends reads about 19-22 % that month and about 6 % on the
  all-outcome 12-month mean. "After" starts at the first save after a moved cut. CM Design's note: the line holds
  only for a host that saves after the prune finishes, stated plainly in §12 (§5, §11, §12, §13, D42, D44).
- **S38 (CM Design's throughput ruling).** Scale B and the step tables give way to the limit and the formula `steps ≈
  ⌈C/1,024⌉ + K/570 + N/3,000 + 1 ≤ 30 − ordinary commits`: about **3,000 filter keys a month** at half outcomes with
  heavy carry, about 6,400 with one month's carry, about 11,600 with little. Stated here and in the release notes
  beside the monthly-advance assumption. Restated after test 26 to the measured figures: about 2,700, 6,400 and 9,280
  (§5). Above it, the host's remedy is more than one step per boundary, not built. Scale A is 4-10 steps; CM at three
  times its rate uses 6-13 boundaries of 30. Test 26's headline is horizon steps a month (CM's STOP counts steps), at
  scale A and at the limit (§5, §11, §13, D43).
- **N27-N29.** Stale text; `ResourceArchivePruneWalkV1` gains `from`, the enqueue checks every stale entry in
  `(from, to]` is removed, the collapse reads sibling counts, a stale pin entry counts as absent; the B12 check is the
  settlement skip, and the prepare walks the in-force root beside the staged one to list superseded pages (§5, §11).

What changed from revision 6 to revision 7, in short:

- **B14 (CM Design: required).** Pruning is a budgeted pass with a cursor in the root, run in every horizon step and
  in prune-only steps when no advance is open, at most 16,384 keys a commit, at its measured cost (about 0.7 KB
  written and 0.85 KB read an entry). **The host prunes after each close, before the next month-end save.** In review
  r6's model the first month after the first cut is then **2.3 % (half outcomes) and 4.5 % (all)**, against 19.2 % and
  21.5 % without it; test 1 asserts that month against the 15 % line (§5, §11, D35).
- **B11.** The prune deletes canonically (pages collapse when 8 keys or fewer remain), and resource's restore audit
  is stale-aware, so a save taken mid-prune restores through the checked wrappers (§5, §7, D32).
- **B12.** The scope slot is keyed by root id, so a lookup after a close in the same boundary walks the new root
  (§6, D33).
- **B13.** In-force filter pages a build replaces are listed nowhere and left to the sweep; F372 deletes only
  earlier staged pages (§5, D34).
- **S29-S32.** No first-commit index rebuild (revision 8: entries without `r` read as `F − 1`); `selected`
  fills last; the build inserts every leaving key and the month table uses one scale per table (revision 8 replaces
  it with the limit); test 30 gains an oracle run and the B11-B14 cases (§3, §5, §11, D36).
- **The pause.** The growth line assumes a monthly advance; catching up takes two advances (§5, §13, D37).
- **N23-N26.** Stale text; N24 taken (a chunk splits a blob at the write limit, so only one blob's read can pass the
  budget); test 27's fork case; "lookup answer" (§3, §5, §11).

What changed from revision 5 to revision 6, in short:

- **S25 (CM Design ruling 2: bound it).** Every horizon commit is a **step** under one host budget, the close
  included. The filter extension is built in budgeted steps into a staged root no lookup reads; the window index is
  no longer rebuilt (entries below the cut count as absent and are pruned in later steps); a cheap closing step
  switches the cut and the filter root together, so the cut stays atomic for replay. **Any step: about 90-100 ms at
  the suggested budget** (1,024 records, 8 MiB read, 2 MiB write); revision 5's close was about 0.2 s, and about
  0.5 s after a pause. A monthly advance takes about 6-9 steps (§5, D29; restated in revision 7).
- **B10.** Test 27 removes and forges the root on a warm run and on its fork, expecting exactly one root load per
  boundary; the no-store case is labelled a regression guard (§11).
- **S24.** The root read lives in a per-scope slot owned by the boundary, not on the fork-shared cache (§6). (0.33.0,
  W1 and G-142 Step 3:) the slot also holds, per root, the interior filter pages the scope walked, and, per head
  directory, the directory and the lookup pages it read, under per-root, per-directory and per-scope byte caps; all
  dropped with the scope (§6).
- **S26.** A chunk takes a source blob's keys all or none; the stall bound assumes no blob size (§5).
- **S27.** The prefill is strict; the restore check does not find damage below the root, the prefill does up to the
  cap (CM Design ruling 1), the audit beyond (§6, §7, D26, D27).
- **S28.** The kernel side: `Arc<ArchiveAttachment { provider, cache }>`, the view accessors, `get`/`insert`, the
  rustdoc contract; host lookups with a store bypass the cache (§6, D30).
- **N19-N22.** Prefill order and bound; the gate's shadow; test 29 as a persistence test; stale text (§6, §11).

What changed from revision 4 to revision 5, in short:

- **B9.** The page cache holds **filter pages only**, one cache **per attached store** (beside the provider, shared
  by forks, cold on every new store), with the 128 MiB cap set on the run. The filter root is read through the
  store once per boundary (the head directory, once per lookup, as today; N22). A run without the opt-in is exactly 0.30.0, and `gap_g52` stands
  unchanged. The one remaining difference, store damage below a cached root, is accepted by CM Design and stated
  (§6, D26).
- **S20.** A host prefill call fills the cache at load, bounded by its cap: about 0.35 s at 10^6 filter keys.
  Test 25 measures the boundaries after a restore with and without it (§6, D27).
- **S21.** Chunks take `R` in source order, and the chunk limit is in both units, records and source bytes. With
  1,024 records and 16 MiB the worst enqueue is about 90-100 ms whatever the blob size (§5, D22).
- **S22.** Archive-name rules are pairwise checks inside `register_plugin`; owner names start with `"{plugin}/"` and
  suffixes have no `/` (§4, D23, D28).
- **S23.** Test 1's extrapolation uses its own measured filter bytes per key (§11).
- **The floor key** is its own literal, `RESOURCE_ARCHIVE_FLOOR_KEY`, never renamed after G-140 ships (§7, D18).
- **N13–N18.** Old key text annotated; test 24's exact shape rule; ΔP defined; test 6's receipt; cache links and
  the two caches told apart; chunk throughput per boundary stated (§5, §6, §11, §20).

What revision 4 changed from revision 3, in short:

- **B7.** The close checks pins against the index as it was before the closing commit, so an uncarried pin behind
  the cut is refused (`PinNotCarried`), never dropped as dangling (§5).
- **B8.** Test 1 asserts CM Design's line in two arms, half and all outcomes, with 64 B per object, a 15 % month cap,
  and a long-run extrapolation that test 24 pins (§11, §12).
- **S14–S16.** Test 17 cuts at a legal point and checks chunks by pin-key order; the enqueue check's reach is stated;
  the host sets the chunk limit `m`, and the enqueue's cost on the caller's thread is stated (§5, §11).
- **S17.** Archive names carry their owner plugin, so a misspelled archive is refused; the rules apply when
  registration closes (§4).
- **S18.** §12 models holders that never close, at 5 % and 20 %, beside the unchanged line.
- **S19.** A process-wide cache of decoded pages, with cold and warm figures against CM Design's 10 ms (§6); replaced in revision 5 (B9).
- **N9–N12, the baseline.** Test 24 checks the split shape; figures carry rate and run length; carried blobs get
  their own list; the all-outcome margin's dependence on bytes per record is stated (§5, §11, §12).

What revision 3 changed from revision 2, in short:

- **B4.** The carry is written in chunks across commits, so any legal cut, the smallest included, always succeeds
  (§5, with a proof). `CarryExceedsCommit` is gone.
- **B5.** The filter is a binary trie: a full leaf splits in two by the next bit, so splits do not come in waves.
  The acceptance is CM Design's: the mean over any 12 consecutive months is at most 5 %, and the worst single month
  is stated beside it (§12).
- **B6.** A participant whose archive has no active owner is accepted and never called (§4).
- **S8.** The restore check follows step A's corrected floor rule: the floor is the lower of the durable save's base
  and the live run's base, and the default is 1 (§7).
- **S9.** This design builds on `e-prd-leg`. Its own leg fallback and test 18 are dropped (§8).
- **S10.** The pin duty falls on the plugin whose root holds the object (§4).
- **S11–S13, N4–N8.** Test fixes and the smaller points (§11, §18).

**Ground it sits on:**

- the 0.31.0 resource state: G-122 demand expiry, G-125 batch leases with resource state format 9, G-139 re-attach;
- `e-prd-leg` (0.31.0): production's input-leg archive fallback at restore;
- G-138 step A as its revision 3 builds it (`.worktrees/g138-g137/docs/proposals/archive-horizon.md`):
  - `canwu_api::ArchivedRecordV1<T, B>`;
  - `ErrorCode::ArchiveBehindHorizon`;
  - the host-kept `ArchiveSweepFloorV1`, its `lowest` rule (fix C3) and the per-plugin floor calls;
  - the kernel `ArchiveSweepHandle` and `archive_sweep_keep_set`;
  - the sweep procedure (exclusion, stuck handles);
  - F372 (a);
  - `CompactedCanwu::archive_reachability_manifest`.

Code starts only after G-122, G-125, G-139 and `e-prd-leg` pass review. It ships after 0.31.0.

The hook API is stated in the hand-back's first section (`run-next/handbacks/g140-design.md`, `## Hook API (for CM
Design)`), and §4 says the same.

## 1. Problem and invariant

Row G-140, verbatim:

> canwu-resource with canwu-sim, the resource archive horizon: G-138's horizon for the resource archive.
> **Contract:** a resource format change dating each page by sim time, with chains from before activation aging from
> activation; a back-reference hook through which a plugin (CM's included) declares the archived records its live
> objects point at, a horizon commit that leaves one out being refused; duplicate checks behind the horizon by a
> filter keeping the request digest and an applied flag for Outcome and Loss keys only, so a sibling-rejected lease
> start and a same-request resend behave as before. **Acceptance:** on a long run the resource store's growth a month
> after the horizon is at most 5 % of its growth before it; a duplicate behind the horizon is refused; the two
> refusals above unchanged; a restore after a sweep equals one before it. W7; after 0.31.0; interim = CM's F372 page
> drop.

CM Design restated the growth acceptance for revision 3: **the growth averaged over any 12 consecutive months after
the horizon is at most 5 % of the growth before it, with the worst single month stated beside it.** §12 gives both
figures.

**Invariant.** With a host-set minimum age `H`, the resource archive keeps three things:

- every commit from the cut on, where the cut is at most `H` plus one advance behind the head;
- every archived record that a live object of any plugin still reads;
- a filter that keeps every duplicate refusal exactly as it is today.

Everything else may be swept. A horizon changes no boundary's settlement, except that a payload behind the horizon
can no longer be read. Every read of such a payload is a recorded refusal or a typed restore error, never a failed
boundary.

## 2. Ownership and affected surfaces

| Crate | Change |
|---|---|
| `canwu-sim` / `canwu-api` | The pin hook: types, registrar calls, descriptor fields, `SimulationView::archive_pins`, `Canwu`/`CompactedCanwu::archive_pins` and (revision 4) `unowned_archive_pin_targets`, and the archive-name rules checked pairwise at `register_plugin` (revision 5). (Revision 5, B9:) the per-store `ArchiveObjectCache`, created with each `set_plugin_archive_object_provider`, kept beside the provider, shared by forks, with `Canwu`/`CompactedCanwu::set_archive_object_cache_bytes` and `archive_object_cache()`, and a scope counter advanced at each boundary. (Revision 6, S24, S28:) the provider and cache bundled as `Arc<ArchiveAttachment>`, assigned together by fork and by both continuation-gate paths (`gate.rs:58`, `:80`); `SimulationView::archive_object_cache` and `archive_scope_slot` (a per-scope slot, replacing the counter); `ArchiveObjectCache::get`/`insert` over `Arc<dyn Any + Send + Sync>`; `ArchiveObjectCacheHandle`. All additive; never serialized. |
| `canwu-resource` | <ul><li>Limits, root horizon state, dated receipts, lookup entry `r`.</li><li>The horizon advance: line, host-chosen cut, chunked `carried`, filter.</li><li>The admission check in a view.</li><li>The lookup answer (breaking), duplicate sites, the host participant read, walkers, marking, restore check, floor key and floor call, and the conversion to `ArchiveSweepHandle`.</li><li>The archive name constant `RESOURCE_ARCHIVE_PIN_ARCHIVE` and the floor key literal `RESOURCE_ARCHIVE_FLOOR_KEY` (revision 5).</li><li>The filter walk through the per-store cache, `prefill_resource_archive_filter_cache` and `ResourceArchiveCarryLimitV1` (revision 5); the strict prefill, `ResourceArchiveStepBudgetV1` in place of the carry limit, the build and prune steps (`ResourceArchiveFilterBuildV1`, `ResourceArchiveSourcePositionV1`, the advance's cursor and staged root) and the lookup rule for stale entries (revision 6).</li><li>State format 9 → 10.</li></ul> |
| `canwu-production` | <ul><li>A pin participant.</li><li>A horizon-aware witness check and chain walk.</li><li>Mapping the answers of `e-prd-leg`'s leg fallback (§8).</li><li>Callers of the lookup answer.</li><li>`r: None` in `archive.rs:413`, `:670`.</li></ul> |
| `canwu-fiscal` | `r: None` in the `ResourceArchiveLookupEntryV1` literals at `archive.rs:879`, `:1510`. Its lookup pages stay byte-identical. |
| `canwu-force-supply-reference` | A pin participant, callers of the lookup answer, `r: None` at `archive.rs:947`. |
| `canwu-economy-reference` | A pin participant and callers of the lookup answer. |
| `benchmarks/performance-harness` (outside the workspace) | `src/bin/resource-archive-profile.rs:23`, `:251`, `:263` call `archived_resource_operation_outcome`; `.is_some()` becomes `.as_found().is_some()`. `src/bin/production-archive-profile.rs:1165-1167` runs production alone, which still activates (B6). |

**Tests that break because the lookup answer changes:**

- the resource tests `gap_g52_resource_archive_lookup.rs`, `gap_g54_resource_archive_volume.rs`,
  `gap_g63_resource_transit_history.rs`, `gap_g65_resource_partial_loss.rs`, `resource_budget_skip.rs`,
  `resource_contract.rs` and `resource_ingress_skip_trace.rs`;
- economy `tests/grain_harness.rs`;
- `cargo test --workspace` does not build the benchmark harness, so its two binaries are checked on their own.

**Production-only runs keep working (B6).** Production registers as a participant on every run. Its tests (PRD
`tests/production_scope_roots.rs:63`, `:567`, `tests/g3_contract.rs:4233-4238`, `:4609-4610` and about 20 more) and
the production archive benchmark run production without resource. A participant whose archive has no active owner is
accepted and never called (§4), so these runs activate and restore as today.

**Downstream break.** CM's host lookups of the resource archive change with the answer.

**Descriptor bytes move on every run**, whether or not the run opts in. Resource always registers as owner, and
production, economy and force-supply always register as participants. Every descriptor hash moves with them.

Nothing period-specific enters the engine. What a downstream plugin holds is declared through the hook.

## 3. Dating, line and cut (R1, S4, S3.6, N5)

Step A dates commits with a stamp map in the production and fiscal roots. Resource does not use that map: its live
root is rewritten by every changing resource boundary (`resource-root-write-cost.md`), so even 64 stamps would cost
every boundary (decision D13). Resource dates commits in their maintenance receipts, which the archive already
authenticates.

**Limits.** `ResourceLimitsV1` gains `archive_horizon: Option<ResourceArchiveHorizonLimitsV1 { min_age: SimDuration
}>`:

- it is omitted while `None`;
- it is fixed at activation, so only new campaigns opt in (R8);
- it has no pin budget and no carry cap (§4, §5).

**Receipts and their fields (N5).** On a run with the limit, `ResourceArchiveMaintenanceReceiptV1` gains these
fields, each omitted while absent:

| Receipt | Fields |
|---|---|
| `Committed` (any commit applied under the limit) | `revision` (the head revision after the commit), `applied_at = context.at`, `head_record_count` (selected records counted after the commit) |
| `Committed`, horizon commit | the above, plus `carry_chunk` (its chunk number in the advance, from 1) and, on the closing commit, `dangling_pins` |
| `RejectedStale`, horizon commit | `horizon_refusal` only |

The line and cut checks (§5) read `Committed` receipts only. A `RejectedStale` receipt never carries `revision`, so a
stale commit can never stand in for an applied one at the same head.

**Finding a receipt.** A receipt is keyed by `sequence`, which comes from `next_admitted_sequence`, shared by every
admitted operation. It is not the revision. So:

- every receipt is found by its sequence: hot in `archive_maintenance_receipts`, otherwise through the head's lookup
  index (`ArchiveMaintenanceReceipt(sequence)`);
- the horizon extension names the sequences it relies on;
- the boundary checks the phase (`Committed`) and the `revision` each named receipt records.

**Which commit archives a receipt.** An applied commit's receipt becomes a hot candidate at once. Any later commit,
ordinary or horizon, may select it, in terminal-sequence order. A horizon commit always selects at least the previous
receipt (R6).

The receipt of commit `c` is therefore archived by a commit `> c`. When `c` is at or after the cut, that receipt is
in the window.

**Root state.** `ResourceState` gains `archive_horizon: Option<ResourceArchiveHorizonStateV1>`, omitted while `None`.
Its size is constant, about 600 B:

```rust
pub struct ResourceArchiveHorizonStateV1 {
    pub dated_from: SimTime,                 // applied_at of the first commit applied under the limit
    pub line: Option<ResourceArchiveLineV1>, // the refusal line
    pub cut: Option<ResourceArchiveCommitPointV1>, // records behind it leave
    pub advance: Option<ResourceArchiveAdvanceV1>, // an advance opened and not yet closed (§5)
    pub filter_root: Option<String>,
    pub filter_count: u64,
    pub first_limited_revision: u64,         // revision 7 (S29): the first commit applied under the limit
    pub prune: Option<ResourceArchivePruneV1>, // revision 7 (B14): a prune pass open since the last close
}
pub struct ResourceArchivePruneV1 {
    pub cut_revision: u64,          // entries with `r` below this are stale
    pub cursor: Option<String>,     // the last key digest the pass has passed; None at the pass's start
    pub pruned: u64,                // entries removed so far in this pass
}
pub struct ResourceArchiveCommitPointV1 {
    pub revision: u64,
    pub receipt_sequence: u64,
    pub directory_root: String,
    pub behind_record_count: u64,   // selected records of all commits before it
}
pub struct ResourceArchiveLineV1 { pub point: ResourceArchiveCommitPointV1, pub before: SimTime }
pub struct ResourceArchiveAdvanceV1 {
    pub cut: Option<ResourceArchiveCommitPointV1>, // r8 S39: None is the "nothing" cut, revision 1, behind count 0
    pub chunks: u32,
    pub build_cursor: ResourceArchiveSourcePositionV1, // revision 6 (S25), §5
    pub staged_filter_root: Option<String>,             // revision 6
    pub staged_filter_count: u64,                       // revision 6
}
```

**Undated chains (R1).**

- The engine sets `dated_from` at the first commit it applies under the limit. No host supplies it (r2 F5).
- A receipt without `applied_at` is dated at `dated_from`. Such a receipt exists only if a root was activated with an
  archive already present.
- Such a chain therefore leaves no earlier than `H` after that commit.
- **Against the row's "from activation" (N5).** `dated_from` is the first commit under the limit, which is at or
  after activation. Dating an undated chain later than activation only makes it age later, so nothing leaves
  earlier than the row allows. It may leave up to one commit interval later, which the window bound already allows.

**Line (R5, S3.6).** Advance `k`'s line `L_k` is the oldest commit stamped at or after `before`, capped at the head
before the commit that opens the advance.

- When every commit is older than `before`, the line is that head. It is never the opening commit itself, so no
  directory names its own id and every line receipt exists.
- Everything behind the line was stamped before `before`.
- A record closes no later than the commit that archives it settles, so nothing newer than `before` is behind the
  line.
- **A line at revision 1 (N5).** The first commit has no predecessor, so the "receipt of `L_k − 1` is dated before
  `before`" check is vacuous. Only the receipt of `L_k` is checked.

**Cut (B2, B4).** Advance `k`'s cut `C_k` is chosen by the host when the advance opens:

- any applied revision in `(C_{k-1}, L_{k-1}]`;
- the default is `L_{k-1}`;
- it only moves forward;
- the first advance has no `L_0` and cuts nothing. **The "nothing" cut is revision 1** (revision 8, B15): nothing
  has `r < 1`. **It is a value, not a commit point (review r8, S39):** `ResourceArchiveAdvanceV1.cut` and
  `ResourceArchiveHorizonOpenV1.cut_receipt_sequence` are `None` for it, which reads as revision 1 with behind count
  0 in every comparison, and the opening check reads a receipt only for a cut that moves. The root's `cut` stays
  `None` until a close moves it past 1. On a root with `F > 1` no advance opens while its line would be revision 1
  (`before ≤ dated_from`): nothing could leave then, and the prepare answers `Ok(None)` (N31);
- with `C_k = C_{k-1}`, the advance only redraws the line.

The cut takes effect when the advance closes (§5). Until then `cut` stays `C_{k-1}` and `advance.cut` holds `C_k`.

**Lookup entry `r` (S4).** Lookup entries gain `r`, the revision of the commit whose blob holds the record. It is
written by every commit applied under the limit and omitted otherwise.

- **No rebuild (revision 7, S29).** Revisions 1-6 had the first horizon commit rebuild the whole index with `r`, an
  O(archive) step outside any budget. Revision 7 drops it. An entry without `r` can exist only on a root activated
  with an archive already present, and it comes from a commit before `first_limited_revision`, the first commit
  applied under the limit (new in the root). **One rule everywhere (revision 8, B15): an entry without `r` reads as
  revision `F − 1`**, where `F` is `first_limited_revision`: in `R`, the source order, the pin check, lookups, the
  prune, `PrunedNotStale`, the audit, admission (`r ≥ line`) and `CarriedNotBehindCut` with its enqueue check (N32).
  **`F − 1` is a reading, never written:** a page that a commit or the prune rewrites keeps such an entry without
  `r`, and the audit's rebuild writes pre-`F` records without `r`. **The build cursor uses each record's commit
  revision**, which the directory walk knows, not `F − 1` (N32). Revision 7 gave it three values ("before `F`" for lookups, 0 for source
  order and `R`, "always stale" for the prune and the audit), which lost or mis-answered pre-activation records.
- **The cut respects that bound.** While the root's `first_limited_revision` is above 1, a target cut must be the
  previous cut or at least `first_limited_revision` (`CutMisplaced` otherwise), so every entry without `r` is
  exactly on one side: every cut is either the "nothing" cut 1 (at most `F − 1`) or at least `F`, so an entry read as
  `F − 1` is behind exactly the cuts that moved past `F`. The default cut is `L_{k-1}` when it meets this, else the
  previous cut (the advance only redraws the line). In source order such entries sort at `F − 1`, which keeps a
  blob's records together.
- **A close whose cut did not move opens no prune pass** (B15): it has nothing new to prune. This also spares a new
  campaign `H + 1` idle index walks before its first moving cut.
- For CM's new campaigns, activated with the limit and no archive, every entry has `r` and the rule never binds.
- Before the first moving cut, every entry, `F − 1` included, is at or after the cut 1, so the stale-aware audit
  treats every pre-activation key as a window key, as it must. This rule is resource's only: step A's production and fiscal horizon indexes use the same lookup
  helpers with `r: None` (N6).

**Format numbers.**

- `RESOURCE_STATE_FORMAT_VERSION`: 9 → 10, on top of G-125.
- Added, omitted while absent: the receipt fields, lookup `r`, directory `horizon` and `carried`.
- New: one namespace for filter pages.
- Unchanged: blob format 1, and every kernel format.

## 4. The back-reference hook (R2, B1, B2, B6, S1, S10)

**Types and calls.** Kernel types, re-exported by `canwu-api`:

- `ArchivePin { archive, key }`;
- `ArchivePinHolder { plugin, holder }`;
- `ArchivePins` (the collector);
- `ArchivePinSet { archive, pins: BTreeMap<key, BTreeSet<ArchivePinHolder>> }`;
- `PluginArchivePinParticipant = fn(&SimulationView, &mut ArchivePins) -> Result<(), CanwuError>`.

Registrar calls:

- `register_archive_pin_owner(archive)`;
- `register_archive_pin_participant(archives, handler)`.

Both go into the descriptor, and §2 notes that descriptor bytes move.

**Archive names (S17, S22).** An archive name is `<owner plugin name>/<suffix>`: the owner's plugin name, a slash,
and a non-empty suffix **with no `/` in it**, all canonical text. Plugin names may themselves contain `/` (SIM
`mod.rs:1791-1797` refuses only empty or padded names), so the owner part of a name is **everything before its last
`/`**; call it `owner_of(name)`. An owner may register only names that start with `"{its plugin name}/"`, slash
included, and whose suffix has no `/`; together these say `owner_of(name)` is the owner. So plugin `canwu` cannot
own `canwu-resource/archive` (revision 4's rule, without the slash, let it). This is the shape of step A's fiscal floor key (`canwu-fiscal/archive`). Resource owns
`"canwu-resource/archive"`, exported as `canwu_resource::RESOURCE_ARCHIVE_PIN_ARCHIVE`, and participants use the
constant.

**Registration rules (B6, S17, S22).** Refused with `InvalidPluginRegistration`:

- a second registration of the same kind by one plugin;
- an archive name that is empty, not canonical text, has no `/`, or an empty suffix, or is listed twice;
- an owner registering a name that does not start with `"{its plugin name}/"`, or whose suffix contains `/`;
- two owners of one archive;
- **a participant naming an archive `X` when plugin `owner_of(X)` is registered but does not own `X`.** This
  catches a misspelled suffix, such as `canwu-resource/archve`, which revision 3 accepted silently.

A participant naming `X` while **no plugin `owner_of(X)` is registered** is **accepted and never called**. No owner
exists to ask for its pins, and no horizon exists to cut its records. So production, which always registers as a
participant of `RESOURCE_ARCHIVE_PIN_ARCHIVE`, activates and restores alone, as its tests and the production archive
benchmark do.

**When the rules run (S22).** canwu-sim has no single "registration closes" moment: `new_with_plugins` does not
close registration, and the flag is set lazily by the first execution call at about ten sites, some inside a clock
transaction (review r4). So every rule is a **pairwise check run inside the `register_plugin` call that registers
the second member of a pair**, whatever the order:

- a plugin `q` registering checks its own names (the rules on one plugin), its owned names against the owners
  already registered, and every participant already registered that names an `X` with `owner_of(X) = q`: `q` must
  own `X`;
- a participant registering checks each target `X` against the plugin `owner_of(X)` if it is already registered.

Each pair meets once, when its later member registers, so the result does not depend on the order: `&[&Production,
&Resource]` and the reverse are both accepted, and a bad pair is refused at the same `register_plugin` call either
way. A restore rehydrates the saved descriptors through the same registration path, so the same checks run there.
No name error ever surfaces from `advance_to` or an ingress call. A run cannot gain or lose an owner after its first
execution call, since registration is closed then. `archive_pins` runs every participant registered for the
archive, whatever their order.

**A misspelled owner plugin name** (`canwu-resourse/archive`) cannot be refused, because it looks exactly like an
absent owner. The constant prevents it in Rust code. For the rest, a host read lists the inert targets:
`Canwu::unowned_archive_pin_targets()` and the `CompactedCanwu` form, returning `BTreeSet<(participant plugin,
archive)>`, computed when it is called from the registered descriptors. CM's integration test asserts it is empty
on CM's full plugin set.

Readers:

- `SimulationView::archive_pins(archive)`, for the owner only;
- `Canwu::archive_pins(archive)` and `CompactedCanwu::archive_pins(archive)`. For an archive with no active owner
  they fail with `InvalidInput`, naming the archive (N12); there are no pins to give.

Resource's pin key is `resource_archive_pin_key(&key)`, the 64-hex lookup digest. Chunks are no longer in pin-key
order (revision 4, N12): from revision 5 they take `R` in source order, by the pre-commit entry's `r`, `blob_id` and
`ordinal` (§5, S21). Pin keys stay the identity of a pin and its sort order in `ArchivePinSet`.

**The pin rule (B1, S10).** The plugin whose root holds a live object pins every archived key that any plugin's
system, command or restore check reads for that object. It pins from the moment the object first holds the key, hot
or archived, until the object leaves that root. Leaving into the plugin's own archive counts as leaving. A plugin
that reads another plugin's objects says so in both plugins' docs.

- So the duty falls on the holder, whose handler can see the object.
- **A pin, once dropped, stays dropped (N12).** When a holder's handler stops emitting a key for an object, it may
  emit it again for that object only after a new holding passed `resource_archive_pin_admissible_in_view`. Otherwise
  `R` could gain a key after an advance opens, which the no-stall proof (§5, step 1) excludes.
- Example: economy's system reads a force-supply externality's outcome, leg and consumption (ECO
  `plugin.rs:2300-2361`). Force-supply holds the externality, so force-supply pins them, and both crates' docs say
  so.
- A handler reads only its own plugin's states (a scoped view), current records only, no retained evidence and no
  archive objects.
- It costs O(its live holders).

**No budget; only the carry is charged (B2; CM Design's preference).** `archive_pins` takes no count budget, and
`ArchivePins::pin` refuses nothing but a malformed key or label (`InvalidPayload`). This is sound for three reasons:

- **Pin count is bounded by state that already exists.** Each handler emits pins from its own live records, which
  that plugin's own limits already bound. Collecting them is O(Σ holders + P log P) time and about 200 B per pin of
  transient memory, proportional to state the run already holds. Nothing persists.
- **Resolving pins does not grow with P on the I/O side.** Each pin is resolved through the window lookup index with
  a per-apply page memo. Each index page is read at most once, so the I/O is at most one window index (about 0.2 KB
  × window records), plus P lookups in memory. Pins are collected and resolved only when an advance closes.
- **The carry is written in chunks** of at most 16,384 records a commit (§5). No amount of pinned records can stop an
  advance, so nothing has to bound the pin count.

A revisable `max_pins` is therefore not needed.

**Admission is checked in state, where the holding is written (S1).**
`canwu_resource::resource_archive_pin_admissible_in_view(view, &key) -> Result<bool, CanwuError>` passes for a record
that is hot (root or hot terminal bucket), or archived with `r ≥ line`.

- The boundary system or command settlement that first writes a holding of an already archived record calls it,
  against the resource root at its own cut. A refusal is that operation's recorded refusal.
- A host-side `resource_archive_pin_admissible(state, store, &key)` exists, but it is advisory only: a host's check
  can be several commits stale.
- Production's witness creation (PRD `plugin.rs:2496-2590`) adds no holding, because its inputs are already held, so
  it needs no check.
- No Canwu plugin first holds an already archived record. Every Canwu holder pins from the time the record was hot.

**The lag, with a host-chosen cut.** Advance `k` opens with line `L_k` and target cut `C_k ≤ L_{k-1}`.

- Since boundary `b_{k-1}` (where `L_{k-1}` was drawn), admission at any later cut refuses new holdings of records
  with `r < L_{k-1}`.
- In `b_{k-1}` itself, a system of the same or an earlier phase sees the old line `L_{k-2}`. Its new holdings
  therefore name records with `r ≥ L_{k-2}`, and they are committed by the end of `b_{k-1}`.
- So every pin on a record behind `C_k` exists before advance `k` opens, in a later boundary. Two commits never apply
  in one boundary, because the second meets a changed root and is stale.
- The set advance `k` must carry only shrinks after `b_{k-1}`, so a host's prepare is never made stale by new pins.

**The cut of the read.** It is the calling system's cut: committed state plus `SameBoundary` writes of earlier
phases. Resolution reads the root and the hot terminal buckets. The lifecycle already declares
`resource_hot_terminal_state_key()` (N2).

**Host-held references** are declared through a plugin the host registers (D1). CM Design's ruling D12: evidence a
game needs past the horizon belongs in the host's own records (CM's `IllicitTrace` records). The hook is only for
live objects that read the archive.

**Canwu's participants (B1).** Each row pins from that plugin's own live records:

| Plugin | Pins |
|---|---|
| `canwu-production` | For every facility project and execution its root holds, in any lifecycle state: <ul><li>each input's `Consumption`, `Outcome` and `AllocationLeg`;</li><li>each output request's `Outcome(operation_key)`;</li><li>`ExternalCompletionParticipant(completion_certificate.acquisition)`.</li></ul> |
| `canwu-force-supply-reference` | <ul><li>For every externality intent whose saga has no `externality_outcome_source`: `Outcome(intent.operation_key)`, `AllocationLeg` of its consumption intent's `allocation.id`, and `Consumption(id)` from `intent.resource_outcome.result_ref`. Economy reads these; force-supply holds the object.</li><li>For every consumption intent in `intents`: `ExternalCompletionParticipant(completion_certificate.acquisition)`, and its `resource_outcome` `Outcome` when it has one.</li><li>For every terminal receipt in `terminal_receipts`: its `resource_outcome` `Outcome`.</li></ul> |
| `canwu-economy-reference` | For every entry of `resource_consumption_intents`: `Outcome(operation_key)`. |
| `canwu-resource` | None. Its root never names an archived record. |

**Every archive read outside resource, checked against the lists (B1, N7):**

| # | Site | Reads | For which live object | Pinned by | If not `Found` |
|---|---|---|---|---|---|
| 1 | PRD `plugin.rs:760` (route an ack) | `ExternalCompletionParticipant` | an execution or project of production | production | Today's `None`: route refusal, recorded |
| 2 | PRD `plugin.rs:1503` (settle `AcknowledgeParticipantCompleted`) | same | same | production | Today's `invalid`: refusal recorded at `:1132-1137` |
| 3 | PRD `plugin.rs:2936` (output keys) | `Outcome(output key)` | a duplicate check, not a holding | the filter | `Found` or `BehindHorizon(Filtered)` means held |
| 4 | PRD `plugin.rs:4106` (validate `AcknowledgeParticipantReleased`) | `ExternalCompletionParticipant` | an execution or project | production | Today's `invalid`: refusal recorded |
| 5 | PRD `plugin.rs:4138` (validate `AcknowledgeParticipantCompleted`) | same | same | production | same |
| 6 | PRD `query.rs:692` (`exact_resource_archive_record`, restore), and host-side witness creation (PRD `plugin.rs:2561` → `query.rs:602`) through the same helper | inputs' `Consumption`, `Outcome` and `AllocationLeg` (the leg from `e-prd-leg`), outputs' `Outcome`, `ExternalCompletionParticipant` | every execution or project in the root | production | `ArchiveBehindHorizon` at restore and at witness creation |
| 7 | ECO `plugin.rs:1632` via `:933` | `Outcome` of an authorized consumption intent | economy `resource_consumption_intents` | economy | Today's `missing`: refusal recorded |
| 7 | ECO `plugin.rs:1632` via `:2300-2360` | `Outcome`, `AllocationLeg`, `Consumption` | force externality intent without outcome source (force root) | force-supply (the holder) | Unreachable while pinned. The `?` at `:2027` sees `Found` |
| 8 | FSR `plugin.rs:1055` (ack validator) | `ExternalCompletionParticipant` | consumption intent | force-supply | Today's `None` path |
| 9 | FSR `plugin.rs:1257` (`resolve_resource_outcome`) | `ExternalCompletionParticipant` | consumption intent, live by `:655-663` | force-supply | Unreachable while pinned |
| 10 | FSR `query.rs:326` (`check_resource_outcome`, restore) | `Outcome` | intents with an outcome; terminal receipts | force-supply | `ArchiveBehindHorizon` at restore |

A packet about an object that has already left its plugin's root, such as a late duplicate ack, finds no pin. It
meets today's "unavailable" path at sites 1, 2, 4, 5, 7 and 8, which is a recorded refusal in each.

**The host participant read (N7).** `resource_external_completion_participant(run, store, acquisition)` (RES
`query.rs:528-560`) is a trusted-host read, not a holding. Its answers:

- `Found` gives `Some(participant)`;
- `Absent` gives `None`, as today;
- `NotInWindow` gives `Err(ArchiveBehindHorizon)`, naming the cut. It is never `None`, so a host is not told "never a
  participant" about one that left (the R10 trap).

**CM's duties** (CM Design, r1 answers):

- CM's plugins follow the pin rule: the plugin that holds the object pins;
- CM's stateless `local_transfer` driver keeps its request records' retention inside the horizon, or pins them
  through its host plugin;
- D39 traces need no pins (D12).

## 5. The horizon advance: chunked carry (R6, B2, B4, S3.6, N8)

**Why chunks (B4, CM Design's ruling).** In revision 2 a horizon commit had to carry every pinned record behind its
cut at once, in a room of 16,384. One revision can hold more pinned records than that: up to 16,384 carried plus the
pinned records it selected. No cut can split a revision, so such a revision stalled every later cut. Revision 3
splits the carry instead: an advance writes its carry in chunks of at most 16,384 records, one chunk a commit, and
the cut moves only when the last chunk has applied.

**An advance.** Advance `k` is one or more horizon commits:

- the **opening** commit draws the line `L_k` and fixes the target cut `C_k`;
- each horizon commit of the advance, the opening one included, carries one **chunk**;
- the **closing** commit is the one whose chunk leaves no pinned record behind `C_k` and after which the filter build
  is complete. The cut and the filter root switch there together (revision 6); the window index is not rebuilt, its
  entries below the cut are pruned by later steps (revisions 6 and 7).

When the carry fits one chunk, the opening commit also closes, which is revision 2's single horizon commit.

Ordinary commits may apply while an advance is open. They do not touch the line, the cut or the carry.

**Shape.** A horizon commit is an ordinary commit with two additions:

- **`selected`:** the usual hot candidates, always at least the previous receipt, so the commit is never empty and
  the count advances. In a horizon step they share the step's budget (revision 6).
- **`carried`:** a chunk of archived records in source order (revision 5, S21: below), copied into blobs of their
  own. It has room for
  16,384 records (`MAX_RESOURCE_ARCHIVE_CARRY_RECORDS`), outside the `MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS` room that
  `selected` uses. The host may choose a smaller chunk limit (S16, below).
- **Where carried blobs go (N11).** The directory lists them in their own list, `carried: { record_count, blobs }`,
  with at most `MAX_RESOURCE_ARCHIVE_COMMIT_PAGES` (64) blob ids. The existing 64-page checks on the directory's own
  `blobs` (RES `archive.rs:658`, `:1449`) are unchanged, and the same bound is applied to `carried.blobs`. The audit's
  newest-first dedup (`archive.rs:2607-2653`) already handles a key archived in two commits.
- **Counts:** `archived_record_count` advances by `selected` only. `carried.record_count` counts the copies.
- **`horizon` extension** (`ResourceArchiveHorizonCommitV1`):

  ```rust
  pub struct ResourceArchiveHorizonCommitV1 {
      /// Present on the opening commit only.
      pub open: Option<ResourceArchiveHorizonOpenV1>,
      /// Revision 6 (S25): the filter build of this step, if any.
      pub build: Option<ResourceArchiveFilterBuildV1>,
      /// Revision 6 (S25): stale index entries this step removes (sorted), at most what the budget allowed.
      pub pruned: Vec<String>,
      /// Revision 7 (B14): present when this step walks the prune pass; `to` is the last key passed,
      /// or None when the walk reached the end of the key space and the pass ends.
      pub prune_walk: Option<ResourceArchivePruneWalkV1>,
      // revision 8 (N28): struct ResourceArchivePruneWalkV1 { from: Option<String>, to: Option<String> },
      // `from` must equal the pass's cursor (None at the start of the key space).
      /// The cut moves to the advance's target with this commit.
      pub closes: bool,
  }
  pub struct ResourceArchiveFilterBuildV1 {
      pub from: ResourceArchiveSourcePositionV1,  // must equal the advance's build cursor
      pub to: ResourceArchiveSourcePositionV1,    // the new cursor; `C_k`'s first position when the build is done
      pub staged_root: Option<String>,            // the staged filter root after this step (None while empty)
      pub staged_count: u64,
  }
  pub struct ResourceArchiveSourcePositionV1 { pub revision: u64, pub blob_id: String, pub ordinal: u32 }
  pub struct ResourceArchiveHorizonOpenV1 {
      pub before: SimTime,
      pub line_revision: u64,
      pub line_receipt_sequence: u64,
      pub line_previous_receipt_sequence: Option<u64>, // None when the line is revision 1
      pub cut_revision: u64,
      pub cut_receipt_sequence: Option<u64>,       // r8 S39: None for the "nothing" cut
  }
  ```

**Every directory from the first horizon on** carries `ResourceArchiveDirectoryHorizonV1 { line, cut, filter_root,
filter_count }`, the values in force after that commit. The root's `ResourceArchiveAdvanceV1` gains `build_cursor`
and `staged_filter_root` / `staged_filter_count` (revision 6), so a save taken mid-advance restores with them. Each walk learns from its starting directory where to stop.

**Prepared host-side.**

- `prepare_resource_archive_horizon(n, budget, open, store, now, cut, &pins)` prepares the next **horizon step**
  (revision 6: every horizon commit is a step, the close included). `open: bool` (revision 7, B14) says whether to
  open an advance when none is open; with `false` and a prune pass open it prepares a prune-only step. **It returns
  `Ok(None)` when nothing is due** (revision 8, S34): `open` is `false` and neither an advance nor a pass is open;
  **also with `open` `true` when no forward line can be drawn** (no head, `LineNotForward`, or S39's case) and no
  pass is open; with a pass open it then prepares a prune-only step (review r8, N31).
- **The host's cheap read (revision 8, S34).** `resource_archive_horizon<H: CanwuRun>(run: &H) ->
  Result<Option<ResourceArchiveHorizonStateV1>, CanwuError>`, through `targeted_read` of the live resource root only
  (not `resource_state`, which attaches every hot bucket, RES `query.rs:250-262`). `None` without the limit. It gives
  the cut, the line, the open advance, the open prune pass and the filter root, which is all the host's duty needs:
  whether to run another step, whether the pass is done before the month-end save, and the root for the prefill.
  `resource_archive_filter_root(run)` (§6) is its `filter_root`, kept as a sibling for the prefill. `budget` is the host's per-step budget (S16, S21, S25; CM
  Design rulings of 2026-12-11), the same for every step:

  ```rust
  pub struct ResourceArchiveStepBudgetV1 {
      pub max_records: u32,             // carried records a step; 1 ..= 16,384; default 16,384
      pub max_read_bytes: Option<u64>,  // store bytes a step's enqueue reads; None, or at least 1 MiB; default None
      pub max_write_bytes: Option<u64>, // store bytes a step's enqueue writes; None, or at least 1 MiB; default None
  }
  ```

  - `max_records` bounds the state room; the two byte limits bound the caller-thread time (§5, "Where the work
    runs"). Revision 5's `max_source_bytes` becomes `max_read_bytes` and counts every read, not only source blobs.
  - They work as the candidate limit `n` works for `selected` (RES `archive.rs:735-753`): host choices, never state.
    The apply checks the room (16,384 carried records, 64 carried blobs), never the budget.
  - With no advance open and `open`, it opens one: `cut` is `None` for the default `L_{k-1}`, or the host's choice. With an
    advance open, `cut` must be `None` or the advance's target, otherwise it is refused host-side (`InvalidInput`).
  - `pins` is `Canwu::archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)` or the `CompactedCanwu` form.
- **What a step holds (S25; revision 7: S30, S31, B14, N24).** The prepare fills the budget in this order, each
  part taking whole units while they fit what the earlier parts left:
  1. **The previous receipt**, which every commit carries (`selected` is never empty).
  2. **The carry chunk (S21, S26, N24).** Let `R` be the pinned keys whose current index entry has
     `C_{k-1} ≤ r < C_k` (an entry with `r` below the cut in force is stale and counts as absent; see "the index after
     a cut" below), in **source order**: by the entry's `r` (an entry without `r` as `F − 1`, §3), then `blob_id`, then
     `ordinal`, all of which the lookup entry carries (RES `archive.rs:180-190`, plus `r`). The chunk is the longest
     prefix of `R` within `max_records` and the byte limits, where a source blob's bytes count once however many of
     its keys the chunk takes. Its unit is a source blob: the chunk takes **every key of `R` in a source blob, or
     none**, except that it splits a blob's keys at `max_records` and, revision 7 (N24), at `max_write_bytes`. A
     split blob is read again by the next chunk. The opening step finds `R` from the pins and the index; every later
     step of the advance reads it from the advance's kept carry set, with no pin lookup (CM Design's ruling on the
     carry set, (a); see "Kept carry set" in §24). The kept set spares the pin lookups only: each carried key's
     lookup path is still read, by the assembly's entry check and the commit's path rewrite, so the step reads it
     when it sizes the unit and charges it exactly with the unit's blob, as it does each selected key's path (CM
     Design ruling, G-140 run 4 point 2, 2026-12-11; about 0.85 KB a key at test scale).
  3. **The filter build (S25, S31).** The leaving records are those in `[C_{k-1}, C_k)`, in source order. The advance
     keeps a **build cursor**, the source position of the next leaving record not yet built, and a **staged filter
     root**, which starts as the filter root in force when the advance opens. The step takes leaving records from
     the cursor while they fit, reading their blobs (each once a step), and inserts **every** `Outcome` and `Loss`
     key of those records into the staged filter, copy-on-write, whatever the key's index entry (revision 7, S31:
     revision 6 skipped carried keys, which cost an index read of about 0.85 KB a key). A key built and also carried
     is harmless: its newer index entry answers first, and a later insert of an equal entry is a no-op. Over time
     this costs nothing extra, because every `Outcome` and `Loss` key is inserted once, when its record first leaves;
     only a key held for good is inserted earlier than it would have been (the `f × p` term of §12). The staged
     filter is then a function of the leaving range alone, independent of the step schedule. Its unit is one leaving
     record.
  4. **The prune (B11, B14).** See "The prune" below. Its unit is one stale entry.
  5. **`selected` beyond the previous receipt (S30)**: hot candidates up to `n`, in what the budget leaves. Revision 6
     filled them first, so at `n` = 4,096 they took the whole write budget and starved the advance. Last, they cannot,
     and the stall bound's "more than three quarters of a limit was new advance work" case holds as stated.
  6. **The close.** `closes` is set when, after this step, `R` is empty and the build cursor has reached `C_k`. The
     close itself writes nothing but the directory: the root's cut becomes `C_k`, its filter root and count become
     the staged ones, `advance` becomes `None`, and, **if the cut moved**, a new prune pass opens (`prune = Some {
     cut_revision: C_k, cursor: None, pruned: 0 }`); a close that did not move the cut opens none (B15).

  **Progress:** a step of an open advance that would otherwise make no progress on it (no carry unit and no build
  unit fit) takes one unit anyway: the first source blob of `R` up to the write limit (N24), or the next leaving
  record. So **a step passes its budget only by reading one source blob larger than what is left**, at about 3.6 µs a
  KB (about 15 ms for a 4 MB blob of 256 records of 16 KB), or by one leaving record's two filter paths (about 15 KB
  of writes).
  **The unit turned down (CM Design ruling, G-140 run 4 point 3, (a), 2026-12-11).** A step sizes a unit by
  reading it. A unit that then does not fit is turned down: the reads made to size it are charged, it is left for
  the next step, and the step reads nothing more. So the read limit can also be passed by at most that one unit,
  its sizing reads included. The unit is not always a source blob. It is one of: a carry unit (a source blob, then
  its keys' lookup paths up to the one that did not fit); a leaving record of the build (the commit directories the
  walk reads first, on the step's first record or when no record is left, its blob unless already read, and the
  filter pages its key's insert reads); a prune leaf (the lookup leaf and the interior pages read to reach it); or a
  selected key (its lookup path). A source blob holds at most 256 records, so its read is bounded while records stay
  within `MAX_HOT_RECORD_BYTES` (64 KiB, not enforced by the engine yet). Commit directories are bounded in count, not yet in
  bytes (hardening item). No format changes; the estimate reports the
  turned-down bytes
  (`declined_read_bytes`). Revision 6's 130 ms case, which was mostly the write, is gone. The prune is not needed for the close.
- **The prune (B11, B14; CM Design's note on revision 7: budgeted, and done before a month-end save).**
  - **Its state.** `prune: Option<ResourceArchivePruneV1 { cut_revision, cursor, pruned }>` in the root (§3). A close
    that moves the cut opens a pass at the new cut with the cursor at the start of the key space; a pass open from an earlier close is
    replaced, which only re-scans keys it had passed. The pass ends (`prune = None`) when a step's walk reaches the
    end of the key space. The host knows it is done when `prune` is `None`, through the cheap read
    `resource_archive_horizon(run)` (revision 8, S34, below).
  - **Its walk.** A step walks the head's index in key-digest order from the cursor, leaf by leaf, removes every
    entry whose `r` (an entry without `r` as `F − 1`, §3) is below `cut_revision`, and stops before the next leaf whose rewrite would
    pass the budget, setting the cursor to the last key passed. It reads each index page once per pass, so a pass
    reads the index once. Stale keys are digests, spread over nearly every leaf, so reading what it prunes and
    reading the index are about the same.
  - **Canonical deletion (B11).** The 0.30.0 index is canonical: a page is interior if and only if more than 8 keys
    share its prefix (RES `archive.rs:190-206`, `:1777-1860`). The prune leaves exactly the index that a fresh build
    would make from the remaining entries: after removing entries, a page whose subtree holds 8 keys or fewer
    collapses into one leaf, up the path as far as the rule requires. To decide that, the prepare needs the entry
    counts of the siblings of each changed bottom interior page, not only the subtree below a collapsing page
    (revision 8, N28): it reads those sibling subtrees (each at most 8 keys once collapsed, or a count read off their
    pages) and the subtree below a collapsing page, and those reads count in the budget. The enqueue recomputes the
    deletion and the collapse, and checks that **every stale entry in `(cursor, to]` is removed**, not only that the
    removed ones are stale (N28).
  - **Room.** At most 16,384 pruned keys a commit, as for `carried`, checked in state (`PruneExceedsCommit`).
  - **In state:** each pruned key's pre-commit entry has `r` below the pass's `cut_revision` (`PrunedNotStale
    { key }`), read through the per-apply page memo; the step's walk starts at the pass's cursor (`PruneMisplaced`).
  - **A prune-only horizon commit (B14).** With no advance open, a horizon commit may carry only a prune: no `open`,
    no carry and no build. The prepare produces it when a pass is open and the host does not ask to open an advance
    (`prepare_resource_archive_horizon(…, open: bool)`, revision 7). `carried` or `build` with no advance open is
    `AdvanceMisplaced`; a prune alone is not.
  - **The host's duty (B14; CM Design's note):** after a close, the host runs prune steps until `prune` is `None`,
    **before the next durable month-end save**. Test 1 asserts that every month-end save holds no stale entry. The
    guide states it.
  - **Its cost** (review r6's model of the 0.30.0 trie, `prune_r6.py`): removing an entry rewrites its leaf and the
    path above, as an insert does: about 670-730 B written and 850 B read a pruned entry. §5's revision-6 figure of
    0.2 KB was the index's size per entry, not its rewrite cost. See the month table below.
  - **Why before the save.** Each month of stale entries held in a save is about 0.22 KB × the leaving records of
    stored index, about 17 % of a month's pre-horizon growth at `b` = 1.3 KB. Review r6's model of test 1 gives the
    first month after the first cut **19.2 % (half outcomes) and 21.5 % (all)** when the entries wait for the next
    advance, over the 15 % cap, and **2.3 % and 4.5 % with the prune done before the save**. Review r7's model
    (`growth_r7.py`, the pass budgeted per step) confirms them: every pass ends in the boundary after its close, the
    first save after the first cut reads 2.3 % and 4.5-4.6 %, the worst month 2.7 % and 5.3-5.5 %, the worst 12-month
    mean 2.35-2.4 % and 4.7-4.75 %, at test 1's rate, at CM's measured rate and at three times it.
  - **The figures' two conditions (revision 8, S37):**
    1. **the pass ends before the month-end save;**
    2. **each cut removes whole months:** the advance opens right after the month-end save (as in test 1 and CM's
       month-end check), or the archive commits are monthly (as at CM). An advance opened mid-month draws its first
       non-zero line mid-month; the first cut then removes half a month, and the first save after it reads about
       51-52 % with the pass done, and the worst half-outcome 12-month mean about 6.4 % (review r7). That is a
       measurement-phase effect, not a store effect, but the figures assume the condition.
  - **A host that always saves before the pass ends** holds a month of stale entries at every save: the first save
    after the first cut reads about 19-22 %, and the all-outcome 12-month mean about 5.96-6.2 % against the 6 % line.
    One late save costs about 17 % of a month, given back at the next save; always saving late fails the line.
- **F372 and the staged tree (B13).** The staged tree starts as the filter in force and shares its pages, so the
  first build step's copy-on-write replaces pages that every lookup still reads until the close. So each build
  step's pages are split:
  - `superseded_filter_pages` names only staged pages written by earlier steps of this advance, which the filter in
    force cannot reach. F372 deletes them when the step's batch is finalized, as today. **How the prepare tells them
    apart (revision 8, N29):** along each path it rewrites, it walks the in-force root beside the staged one; a
    staged page whose id is not the in-force page at the same position was written by an earlier step. Those
    in-force reads count in the step's read budget. The list keeps 0.30.0's rule that a page rewritten to the same id
    is never listed (RES `archive.rs:1766`).
  - The in-force pages a build step replaces are **listed nowhere**. They stay reachable from the root's filter root,
    and so marked, until the close; after it they are unmarked and **the month's sweep removes them**. The close stays
    O(1): it never computes the difference of two trees.
  - So test 1's exact check reads: after each month's sweep, the filter namespace equals the manifest's marks; between
    a close and the sweep it holds the marks plus the replaced in-force pages.
  - `live_resource_archive_filter_pages(head, queued)` covers the tree in force and the staged tree, for the head and
    for each queued commit.
  - Forks: as for today's lookup pages, F372 drops run for one lineage; a fork that shares the store and lives on is
    not subject to another branch's drops (step A's "no fork is kept across a sweep" and F372 rules).
- **What changes when, and why the cut stays atomic (S25; CM Design ruling 2 of 2026-12-11).** Every lookup reads
  only the root's cut, the root's filter root and the head's index:
  - a carry step moves a carried key's entry to a newer revision, which still answers `Found` with an identical
    record;
  - a build step changes only `advance.staged_filter_root` and the build cursor, which no lookup reads;
  - a prune step removes entries that every lookup already treats as absent (below);
  - **only the closing step changes a lookup answer** (N26: a carry step does change the admission answer of the keys
    it carries, which test 17 relies on), and it moves the cut and the filter root together, in one commit,
    in one boundary. Replay applies the same commits in the same order, so it switches at the same boundary.

  So a step never changes what a lookup answers until the close, and the close is O(1) on the caller's thread. That
  meets CM Design's ruling: no caller-thread step passes the host's budget, and the cut stays atomic.
- **The index after a cut.** Revisions 1-5 rebuilt the head's index over `[C_k, head]` in the closing commit, which
  cost O(window) on the caller's thread. Revision 6 does not rebuild it. Instead, **a lookup treats an index entry
  with `r` below the cut in force as absent** and goes on to the filter, which holds that key if it was an
  uncarried `Outcome` or `Loss` key. Stale entries are then pruned in later steps, in budget, before the next
  month-end save. This is a lookup rule for opted-in runs only (no cut exists otherwise), so `gap_g52` is untouched.
  Marking is unaffected: blobs are marked from directories' `blob_ids`, never from index entries (RES
  `plugin.rs:739-741`), so a stale entry keeps no blob alive. The restore audit is made stale-aware (§7, B11).
- **What the enqueue check can and cannot catch (S15).** `enqueue_resource_archive` is generic over `CanwuRun`, and
  `archive_pins` is not on `CanwuRun` (D3), so the enqueue has no pins. It recomputes, from the live state and the
  store:
  - the line and the cut (opening step), with an internal form taking `before` (r2 F13);
  - that the carried keys are in source order, without duplicates, at most 16,384, and each in the index with
    `C_{k-1} ≤ r < C_k`;
  - that each carried copy equals its source record, read from the source blob;
  - the build: the leaving records from the cursor, their keys, and the staged pages written and superseded;
  - the prune: the walk from the cursor, each removed entry stale, the canonical collapse, and the index pages
    written and superseded.

  It **cannot** check that the chunk is the canonical prefix of `R`, that `R` is complete, or that `closes` is right.
  Those depend on the pin set, and only the apply sees it. A wrong pin set is therefore caught only in state, by the
  close check (step 4, B7). A chunk built from a stale or partial pin set is harmless while the advance is open: it
  carries keys behind the cut (extras are allowed, D7), and the close refuses anything left out. A key built into the
  staged filter and carried later is harmless too: its index entry answers first, and a later re-insert of an equal
  entry is a no-op. A horizon enqueue form on `Canwu`/`CompactedCanwu` that calls `archive_pins` itself was
  considered and not taken: it would add a second enqueue entry point, and the in-state close is the check that
  matters anyway.
- Every step lists its `superseded_lookup_pages` and `superseded_filter_pages` (staged ones included) for F372.
- A non-closing chunk updates the cumulative index as an ordinary commit does: the carried keys' entries move to the
  chunk's revision.
- `VerifiedResourceArchiveCommitV1` gains `carried` and `horizon`.

**Applied in state**, first in the lifecycle (archive maintenance, before G-122's expiry sweep). Every failed check
is `RejectedStale` with a `ResourceArchiveHorizonRefusalV1` in the receipt, never a failed boundary.

1. Today's checks: source root, verified handle, `selected`. Then the handle rule: no other retention handle and no
   stale receipt open (`HandleOpen`).
2. Advance:
   - **revision 8 (S33, N30):** `open` while an advance is open, or `carried`, `build` or `closes` while none is open
     and this commit has no `open`, is
     `AdvanceMisplaced`. A horizon commit with no `open`, no advance open and no prune pass open is `PruneMisplaced`.
     So a prune-only step (no `open`, no advance, a pass open) passes step 2. Revision 7 still refused it here
     ("absent while none is").
   - **Opening only, the line:**
     - `before ≤ context.at − min_age` (`LineNotAged`);
     - `L_k > L_{k-1}` (`LineNotForward`);
     - the receipt of `L_k − 1`, when `L_k > 1`, is `Committed`, has `revision = L_k − 1` and is dated before
       `before`;
     - the receipt of `L_k` is `Committed`, has `revision = L_k`, and is dated at or after `before`, or `L_k` is the
       head before this commit (`LineMisplaced`).

     The line's directory root and behind count come from those receipts. The line takes effect for admission at
     once.
   - **Opening only, the cut:**
     - `C_{k-1} < C_k ≤ L_{k-1}`, or `C_k = C_{k-1}` (`CutMisplaced`);
     - the receipt of `C_k` is `Committed` and has `revision = C_k`;
     - `behind_record_count = head_record_count − archived_records` of that receipt.

     The root's `advance` is set to `C_k`, with `chunks = 0`.
3. Step (every horizon commit):
   - at most 16,384 carried records (the host's budget is not state; the room is);
   - every carried key is checked **by its index entry only** (N8): its entry in the **pre-commit index**, the head's
     index before this commit, has `C_{k-1} ≤ r < C_k` (`CarriedNotBehindCut { key }`);
   - **build (revision 6):** `build.from` equals the advance's cursor and `build.to` lies after it, at most `C_k`'s
     first position (`BuildMisplaced`); the advance's cursor and staged root become `to` and `staged_root`. The apply
     reads no leaving blob; the enqueue check vouches for the staged pages, as for today's index pages;
   - **prune (revisions 6-8):** a prune pass is open, `prune_walk.from` equals its cursor and `to` is after it, and
     every pruned key lies in `(from, to]` (`PruneMisplaced`), at most 16,384 keys (`PruneExceedsCommit`), and each
     pruned key's pre-commit entry has `r` (an entry without `r` as `F − 1`) below the pass's `cut_revision`
     (`PrunedNotStale { key }`), read through the per-apply page memo; the pass's cursor and count advance, and the
     pass ends when the step's walk reached the end of the key space; a prune is allowed with no advance open;
   - `build` or `carried` while no advance is open is `AdvanceMisplaced`. The apply reads no source blob; the
     enqueue check vouches that each copy equals its source (S15). Extra carried keys are allowed (D7).
4. Close (`closes` only): the build cursor after this step equals `C_k`'s first position (`BuildIncomplete`), and,
   **against the pre-commit index (B7)**:
   - `view.archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)`; a handler error gives `PinsUnavailable { plugin, code }`;
   - look each pin's key up in the pre-commit index, the same index and per-apply page memo step 3 reads;
   - **a pin fails with `PinNotCarried { key, holder }` exactly when its key is in the pre-commit index with
     `C_{k-1} ≤ r < C_k` and this commit's chunk does not carry it;**
   - every other pin passes: its key is hot, or selected by this commit, or its pre-commit entry has `r ≥ C_k`
     (keys carried by earlier chunks already moved there), or it is not in the index at all, or its entry is stale
     (`r < C_{k-1}`, counted as absent; revision 6);
   - a pin whose pre-commit entry is stale counts as absent (revision 8, N28), so, like a pin in no index, it is
     dangling when not hot;
   - a pin that is neither in the pre-commit index (stale entries counted as absent) nor hot is counted in the
     receipt as `dangling_pins`. The refusal
     needs no hot-bucket read; only this count reads the hot buckets, which the lifecycle already declares.

   Revision 3 resolved pins in the index the closing commit leaves behind. That index holds only `[C_k, head]` and
   the carried copies, so an uncarried pin behind the cut was never in it, was counted as dangling, and was then
   swept. Checking the pre-commit index is the only place an uncarried pin is still visible.
5. Apply as today, with the carried blobs, index entries, prune and build. Increment `advance.chunks` and write the
   dated receipt with `carry_chunk`. On close, set the root's cut to `C_k`, its filter root and count to the staged
   ones, `advance = None`, and open a prune pass at `C_k` if the cut moved (revisions 7-8). Nothing on the close is O(window) or O(cut keys) except the pin check, which runs in
   the boundary, as in revisions 3-5, not on the caller's thread.

**No advance stalls (B4, revision 6).** Claim: any legal target cut, the smallest included, closes after at most

```text
⌈|R_open| / max_records⌉ + ⌈2·T_r / max_read_bytes⌉ + ⌈2·T_w / max_write_bytes⌉ + 2·U + 1
```

applied horizon steps (a byte term only with that limit set), where `R_open` is `R` when the advance opens; `T_r`
and `T_w` are the bytes the advance's carry and build read and write in all (the distinct source blobs of `R_open`,
the leaving blobs, and the filter paths); and `U` counts the units larger than a quarter of the budget they meet (a
source blob, or a leaving record's blob read). Each step's work is bounded by the host's budget, plus at most one
unit, not by the pin set or the window. Below, `m` is the number of keys a chunk takes.

Proof, by induction over the commits applied after the opening one:

1. **`R` never gains a key.**
   - A key enters `R` only by a new pin on a record with `r < C_k`, or by its entry moving back.
   - Entries never move back: a commit only moves a key's entry to its own, newer revision.
   - A new pin on a record with `r < C_k ≤ L_{k-1}` is refused by admission from `b_{k-1}` on (the lag, §4).
   - So, for every commit `j` after the opening one, `R_j ⊆ R_{j-1}`.
2. **Each applied chunk takes its keys out of `R`.** A canonical chunk carries a prefix of `R`, at least one key,
   at its prepare. When it applies, each carried key's entry moves to the chunk's revision, which is after `C_k`, so
   the key leaves `R`. A key unpinned between prepare and apply leaves `R` too.
3. **Every non-closing step makes progress, and the count is bounded (S26, S25).**
   - **Liveness:** a step takes at least one carry unit (every key of `R` in one source blob) or one build unit (one
     leaving record), even when that unit alone exceeds the budget. `R` never gains a key (1) and the leaving range
     `[C_{k-1}, C_k)` is fixed, so carry and build run out after finitely many steps, whatever the blob sizes. No
     blob-size bound is assumed.
   - **The bound:** a non-closing step ends because the next unit does not fit. Either it filled `max_records` (at
     most `⌈|R_open| / max_records⌉` such steps, since a unit is split only there); or the next unit is larger than
     a quarter of the byte limit it fails (each such unit ends at most two steps: the one before it and the one that
     takes it whole); or the step used more than three quarters of that byte limit. In the last case at most one
     unit's bytes, under a quarter of the limit, repeat earlier work (a leaving blob partly built by the previous
     step is read again; a source blob is read by two chunks only where `max_records` or, from revision 7, the write limit
     splits it, and such a step filled that limit; `selected` fills after the advance's units, revision 7 S30),
     so the step did more than half a limit of new work, out of `T_r` or `T_w`.
   - **0.34.0 (H1).** The read limit also bounds the read-back, so `T_r` is the steps' reads plus their read-back,
     and a unit is "larger than a quarter of the byte limit" when its reads plus its read-back are. A carry unit of
     256 keys can pass a quarter of the read limit that way while no stored object does. Tests 17 and 30 count
     stored blobs and filter pages over a quarter of the limit as their `U`, which leaves out a unit's key paths
     and read-back, so their bound holds by the margin of the `T_r` term, not by this proof.
   - Then the build cursor is at `C_k`, `R` is empty, and the canonical prepare sets `closes` on the next step (the
     `+ 1`), or on the last working step itself.

   Source order matters only to this count, not to steps 1-2 or 4-6. The prune is not needed for the close; it runs
   in what the budget leaves (see "Throughput" below).
4. **The closing commit passes step 4 (B7).** Step 4 refuses a pin exactly when its pre-commit entry has `r < C_k`
   and this chunk does not carry it, that is, when its key is in `R` at apply and not in the chunk. By 1, `R` at
   apply is a subset of `R` at prepare, and the closing prepare's chunk is all of that `R`. So no pin is refused.
5. **The cut is any legal one.** Nothing in 1–4 depends on where `C_k` lies in `(C_{k-1}, L_{k-1}]`, so the smallest
   cut always succeeds.
6. **The invariant holds after every commit.** Invariant: every key pinned at any commit resolves hot or to
   `r ≥ cut`.
   - Base: before the first close there is no cut.
   - Step: an ordinary or non-closing commit does not move the cut and moves entries only forward.
   - A closing commit refuses, before it applies, every pin whose pre-commit entry is behind the new cut and is not
     carried now (step 4). Every other pin is hot, or has `r ≥ C_k` already, or is carried by this commit and so has
     `r ≥ C_k` after it, or is dangling. So the invariant holds after the cut moves.
   - Later pins are admitted only for `r ≥ line ≥ cut`.

A commit made stale by the root moving is re-prepared by the host, as any stale commit is today. A pin made without
the admission check (a plugin breaking its contract, test 6) may enter `R` after the opening commit. If it enters
before the closing commit applies, the close refuses (`PinNotCarried`), the host re-prepares, and the next chunk
carries it. So it does not stall the advance either: the refused commit's boundary reconciles the kept carry set,
which places the new pin before the next prepare (§24).

**Where the work runs, and what it costs (S16, S21, S25, S26; CM Design rulings 2 and, of 2026-12-11, 4 and
revision 6's ruling 2).**

- **The enqueue runs on the caller's thread.** `enqueue_resource_archive(&mut run, &prepared, store)` is
  synchronous. Holding the run, it recomputes the canonical step, reading what the prepare read, and then calls
  `store_and_verify`, which writes the new blobs and pages and reads each one back. No boundary runs meanwhile. The
  prepare is a method on `ResourceState` and a store, so a host may run it on another thread from a cloned state; the
  enqueue repeats its reads.
- **Rates** (estimates: VOL's measured 41 ms + 86 ms for 4,096 records, VOL:454-456, about 28 µs a KB of record
  blobs written and read back, and about 16 µs a KB of pages, review r5; reads at VOL's measured 1 ms for a 280 KB
  blob, VOL:436, about 3.6 µs a KB; not measured for carried kinds).
- **Every step, the close included, is bounded (S25):**

  ```text
  enqueue time ≤ max_write_bytes × 28 µs/KB + max_read_bytes × 3.6 µs/KB + one unit
  ```

  where "one unit" applies only to a forced step whose single unit exceeds what is left of the budget; from revision 7
  (N24) that is only one source blob's read, since a chunk splits a blob's keys at the write limit (256 records
  of any size, S26), or one leaving record's blob read and its filter paths. Written bytes follow the records' own
  sizes, not 1.1 KB (S26); the write limit bounds them whatever their size.
- **The suggested CM setting:** `max_records` 1,024, `max_read_bytes` 8 MiB, `max_write_bytes` 2 MiB:

  | Part | At most |
  |---|---|
  | Writes and read-back, 2 MiB at 28 µs/KB | about 57 ms |
  | Reads, 8 MiB at 3.6 µs/KB | about 30 ms |
  | Recompute, encoding and directory | about 5-10 ms |
  | **Any step, the close included** | **about 90-100 ms**, plus one oversized unit if one occurs |

  At VOL's average of 1.1 KB a record a source blob is about 280 KB at most, so the oversized-unit term is about
  1 ms of reads and 8 ms of writes. Only records far larger than 1.1 KB push a step past the budget, and from
  revision 7 (N24) only by the read of one blob: a blob of 256 records of 16 KB is 4 MB, about 15 ms to read, while
  its 115 ms of writes are split across steps at the write limit. CM's records of about 1.3 KB never reach this.
- **The close itself** writes only the directory and the root's horizon fields: a few ms on the caller's thread.
  Revision 5's close, which rebuilt the window index and extended the filter in one enqueue, cost about 0.2 s at
  CM's scale and about 0.5 s after a six-month pause (review r5); in revision 6 that work is the build and prune
  steps, each within the budget.
- **What a month costs in steps, and the limit (revision 8, S38; CM Design's throughput ruling).** Review r7's model
  (`throughput_r7.py`, `limit_r7.py`), at the suggested budget (1,024 records, 8 MiB read, 2 MiB write), one step a
  boundary, the parts filled in order. Unit rates, with each step's keys spread over the key space so every step
  rewrites its keys' leaves and the upper paths: **build** about 3.6-3.8 KB written a filter key, so about 570 keys a
  step; **prune** about 0.7 KB written an entry and the whole index read once a pass, so about 3,000 leaving records a
  step; **carry** the 1.1 KB copy plus about 0.84 KB of the carried key's index path, so the 1,024-record cap binds
  first. With `C` carried records, `K` filter keys and `N` leaving records a month:

  ```text
  horizon steps a month ≈ ⌈C / 1,024⌉ + K / 570 + N / 3,000 + 1     ≤ 30 − ordinary commits (CM: 1-2)
  ```

  **The formula is an upper estimate (review r8, N33):** it runs 1-2 steps above review r7's model at heavy carry and
  at the limit (28.8-29.8 where the model gives 28), because a carry step leaves room for build. Test 26 prints the
  measured steps a month beside it. **CM's ×3 rate at all outcomes** (2,400 keys and records a month) needs 6 / 8 /
  13 steps by the model and 6 / 9 / 15 by the formula at `C` = 0, `N`, 3.5 `N`: the heavy-carry corner meets CM's
  STOP line of 14 by the formula. That corner is unlikely, since credits and expiries are pinned by nobody (§12).

  **The limit**, the largest `K` for 28 steps with 2 ordinary commits (29 with 1), by the formula. The figures
  test 26 measured to fit are beside them: the largest `K` among 70 %, 80 %, … of the formula's figure whose
  advance and prune pass end inside the month, with 2 ordinary commits (release build, `suggested()`, 2026-12-17,
  after the filter-charge fix F1):

  | Carry an advance | Half outcomes (`N` = 2`K`) | All outcomes (`N` = `K`) |
  |---|---|---|
  | none | about 11,600 (11,900); **measured 9,280** | about 13,300 (13,900); **measured 11,970** |
  | one month's leaving records (`C` = `N`) | about 6,400 (6,600); **measured 6,400** | about 9,000 (9,400); **measured 9,000** |
  | 3.5 × `N` (scale A's heaviest: 7,000 at 2,000 records) | about 3,000 (3,100); **measured 2,700** | about 5,150 (5,400); **measured 4,635** |

  At the formula's figure four cells missed their month: the prune pass, or the advance itself, ended after the
  month-end save, at 28 measured steps. The two `C` = `N` cells fit at 27 steps, and the next figure tried (110 %)
  did not.

  - The limit holds within about 5 % for filters of 10^5 to 3·10^6 keys. Scattered carries lower it: with one carried
    record per 30 KB source blob the read limit binds at about 280 records a step instead of 1,024.
  - **The stated limit, for this proposal and the release notes, beside the monthly-advance assumption** (restated
    after test 26 to the figures measured to fit; CM Design, 2026-12-17): about 2,700 filter keys (5,400 leaving
    records) a month at half outcomes with carries up to 3.5 times the leaving records, about 6,400 with a carry of
    one month's records, and about 9,280 with little carry; at all outcomes about 4,635, 9,000 and 11,970. These
    hold with 2 ordinary commits a month and daily boundaries. The formula above is an estimate for other mixes, and
    it overstates the limit by up to 20 % with little carry.
  - **0.34.0 (H1, H2).** The figures above were measured on 0.32.0, whose steps did not charge the read-back. With
    it charged a carry chunk ends sooner, so an advance with a heavy carry takes more steps: the stress row (CM's ×3
    rate, `C` = 3.5 `N`) took 13 steps a month at half outcomes and 15 at all outcomes before. On 0.34.0 those
    cases took 15 and 17 steps. With little carry, `C = N` and `C = 3.5N` respectively, the largest tested fits
    were 9,280, 5,760 and 2,100 filter keys a month at half outcomes, or 11,970, 8,100 and 3,605 at all outcomes.
    Carry-heavy months fit about 10–22% fewer keys because the read-back counts against 8 MiB.
  - **Hosts above the limit are out of scope** (CM Design's ruling). Their remedy is **more than one step per
    boundary**, which this design names and does not build. (Bigger steps break the 100 ms budget; a build ordered by
    key across steps would roughly halve its writes; neither is needed at CM's rate.)
  - **Scale A** (test 1's: 2,000 leaving records and 1,000 filter keys a month, carries 1,000-7,000): about **4-10
    steps** a month, the carry's index paths and the 1,024-record cap included (revision 7 said 4-7).
  - **CM's rates:** measured, 800 records and 400 keys a month: 2, 3 or about 5 steps (no carry, `C` = `N`,
    `C` = 3.5 `N`), 3-7 boundaries of 30 with 1-2 ordinary commits; three times that, 2,400 and 1,200: 4, 6 or 11
    steps, **6-13 boundaries of 30**, about 2.5 times under the conservative limit.
  - Revision 7's scale B table (30,000 records, 15,000 keys a month) is withdrawn: it counted the build as one batch
    (27 MB, where steps of 2 MiB write about 54 MB, so 38-44 steps), and CM Design took that scale out of scope.
- **A pause in advances (review r6's model, `pause_r6.py`, `pause_r6b.py`).** **The growth line assumes a horizon
  advance every month** (CM Design's note on revision 7: stating this is enough). While no advance closes, nothing
  leaves the store, so each paused month grows at the full pre-horizon rate (100 %), and a 12-month window holding
  paused months but not the whole catch-up averages up to about 51-52 % (59-60 % at higher step counts). **Catching up
  takes two advances, not one:** the cut is at most the previous line, drawn before the pause, so the first advance
  after the pause cuts one interval and draws a new line, and the second cuts the rest, about seven months of records
  at `H` = 6. Revision 6's "the first advance after a six-month pause is about six times larger" is withdrawn: the
  second is. The release notes say the line holds for runs that advance monthly, and CM reports paused months apart
  from it.
- **Worst case with no byte limits** (`None`, the default), for comparison: a step does all remaining build and
  prune work at once, as revision 5's close did, and a carry chunk is bounded only by `max_records` (about 290 ms at
  2,048 records with one record in each 30 KB blob, about 2.1 s at 280 KB). A host that needs a time bound sets the
  byte limits.
- **In the applying boundary:** no source or leaving blob is read; the index entries of at most `max_records`
  carried keys and of the pruned keys are read through the per-apply page memo; the build is checked by its cursor
  only; only the closing step collects and resolves pins.
- **Throughput (N18, S25).** At most one archive commit applies per boundary, so an advance needs at least as many
  boundaries as it has steps. **Condition:** the steps of an advance must fit in the boundaries of one advance
  interval (about 30 with CM's monthly advance and daily boundaries), less those that carry ordinary commits, and the
  prune steps must fit between the close and the month-end save. At scale A (4-10 steps a month) and at CM's rates
  (6-13 of 30 at three times its measured rate) this holds with room; above the stated limit it fails, and the
  host's remedy is more than one step per boundary (above). After a pause the catch-up's second advance carries about seven months of work, so the
  cut lags for a few months (review r6: the last catch-up sweep lands 3 months after the pause at 3 steps a month of
  leaving records, 6 months at 8). A step carries `selected` only in what its budget leaves (S30), so a horizon step
  can stand in for an ordinary commit only when the advance's work leaves room. CM's bench reports steps per advance
  at its budget.
- **How often a long carry is needed.** In review r3's 30-year simulation (`carry_r3.py`), carries at about
  1,000-3,000 pinned keys a month mostly stay at 1,000-7,000 records an advance, and reach about 14,500 after a
  six-month pause in advances or with 10 % of pins held for good.
- **Ordinary commits are unchanged.** CM's ordinary archive commits at `n` = 4,096 cost about 127 ms each today, on
  the same thread; that is outside G-140, and CM can lower `n` if it wants those near 100 ms too.

**Trust.** As with today's lookup pages, the pruned index, the filter pages and the carried copies are vouched for
by three things:

- the host's canonical enqueue check, within its limits (S15, above);
- content ids, checked on every read;
- the offline audit (§7).

A boundary does not recompute them, because that would read every leaving blob and every carried source blob.
Everything a refusal or a pin depends on (line, cut, chunk keys, the close against the pre-commit index) is checked in
state.

## 6. Duplicate checks behind the horizon (R4, B3, B5, S3.1, S3.2, N4)

**Filter pages** (`canwu.resource.archive.horizon-filter-page`) form a **binary trie** over the key digest (B5).

- A page at a bit-string prefix covers every filter key whose digest starts with those bits.
- A **leaf** holds at most 64 entries. When an insert would make 65, the leaf becomes an interior page with two
  children, split by the next bit. A child that would be empty is `null`. This is the 16-way rule of revision 2
  with a fan-out of 2: the same copy-on-write path update, the same loader rules, one child slot per bit.
- An **interior page** holds its prefix and two child page ids: `{"prefix": "<bits>", "zero": <id or null>, "one":
  <id or null>}`, about 170 B plus the prefix.
- The prefix is at most 128 bits, written as a string of `0` and `1`. The loader refuses a page deeper than 128 bits,
  a child whose prefix does not extend its parent's by its bit, and an interior page with two `null` children.
- A page holds at most 4 KiB. Pages are content-addressed. A page's id is checked on every read.
- Each entry is one fixed-length lowercase canonical string (B3):

  ```text
  Outcome: <32 hex key digest><16 hex request digest><0|1 applied>   49 characters
  Loss:    <32 hex key digest>1                                     33 characters
  ```

  - The key digest is the first 128 bits of the lookup digest; the request digest is the first 64 bits of the
    outcome's `request_digest`.
  - The length tells the kind. Entries sort by their first 32 characters, and a key appears once.
  - The page loader refuses any other length or character, and a duplicate key.
- **A full leaf fits.** 64 `Outcome` entries are 64 × 52 B, quote and comma included, or 3,328 B. The envelope is
  about 26 B plus the prefix, at most 128 characters, so a full leaf is at most about 3,480 B, under 4 KiB.
- **The deepest full leaf (N4).** A leaf at a `p`-bit prefix can hold at most `2^(128 − p)` distinct keys, so 64
  distinct keys need `p ≤ 122`. Test 16 fills a leaf at a 122-bit prefix.
- Only the `Outcome` and `Loss` keys of records cut and not carried are entered.

**Why a binary split (B5).** In a 16-way trie with uniform keys, every leaf at one depth overflows over the same
short range of key counts, and each split writes an interior page and 16 leaves at once. The monthly cost per key
therefore swings to about 2.5 times its mean for months at a time. A binary split costs one small interior page and
one leaf envelope per 64 keys, and the leaves of one depth split over a doubling of the key count. Simulated, its
worst 12-month mean on bare bytes is within about 20 % of its long-run mean at 100 keys a month or more (§12; N10:
review r3 found 66 B at 100 keys a month over 50 years, 17 % above 56.5 B). Below about 20 keys a month, a month holds
too few splits to average out. The rule is no more complex than the 16-way one, so it meets CM Design's condition.
Its price is depth: about 16 page reads a lookup at 10^6 keys instead of 5, for about the same bytes read. The page
cache below removes that price once warm.

**The page cache (S19, B9, S24, S27, S28; CM Design rulings of 2026-12-11).** CM Design's line: the duplicate
check may add at most 10 ms to a 2,048-item boundary once the cache is warm. Without a cache, each fresh operation key
misses the window index and then walks the filter, about 17-20 page reads at 10^6-10^7 cut keys, each id-checked and
decoded. A 2,048-item boundary would add about 40,000 store reads, roughly 0.1-0.2 s (review r3). A cache scoped to
one boundary would share only the top `log2(2,048)` = 11 levels and be cold at every boundary start, so it cannot
reach the line.

Revision 4's cache was one static per process and also held lookup-index pages; review r4 (B9) showed that changed
the 0.30.0 contract on every run. Revision 5 scoped it to filter pages and one attached store; review r5 found the
B9 fix right and asked for the kernel side (S28), per-scope root state (S24) and a strict prefill (S27). Revision 6:

**The kernel side (S28).**

- **The attachment.** The kernel keeps one host-context value per run, `Arc<ArchiveAttachment>`, holding the
  provider and its cache together:

  ```rust
  // canwu-sim, re-exported by canwu-api. Host context: never serialized, never hashed.
  pub struct ArchiveAttachment { /* provider: Arc<dyn PluginArchiveObjectProvider + Send + Sync>, cache: ArchiveObjectCache */ }
  ```

  `set_plugin_archive_object_provider` makes a new attachment, so a new store always gets a new, empty cache.
  Forks clone the `Arc`, so a fork shares its parent's provider and cache. The continuation gate's two paths that
  assign the provider directly (SIM `gate.rs:58`, `:80`) assign the attachment instead, so a cache can never be
  left paired with another store's provider. A run with no store attached has no attachment, and serves nothing,
  as today.
- **The cache API**, for code inside a boundary and for the prefill:

  ```rust
  impl ArchiveObjectCache {
      pub fn get(&self, namespace: &str, id: &str) -> Option<Arc<dyn Any + Send + Sync>>;
      pub fn insert(&self, namespace: &str, id: &str, value: Arc<dyn Any + Send + Sync>, bytes: u64);
      // (G-140 fix pass, review r1a R5:) the eviction tier; `insert` is the leaf tier.
      pub fn insert_in_tier(&self, namespace: &str, id: &str, value: Arc<dyn Any + Send + Sync>, bytes: u64,
          tier: ArchiveObjectTier /* Leaf | Interior */);
  }
  impl SimulationView<'_> {
      /// The attachment's cache, or `None` with no store attached.
      pub fn archive_object_cache(&self) -> Option<&ArchiveObjectCache>;
      /// This scope's slot (S24): one per boundary, host admission call or detached view; never shared.
      pub fn archive_scope_slot(&self) -> &ArchiveScopeSlot;
  }
  impl ArchiveScopeSlot { // revision 7 (B12): keyed by the object it holds; never shared
      pub fn get(&self, namespace: &str, id: &str) -> Option<Arc<dyn Any + Send + Sync>>;
      pub fn insert(&self, namespace: &str, id: &str, value: Arc<dyn Any + Send + Sync>);
  }
  impl Canwu          { pub fn archive_object_cache(&self) -> Option<ArchiveObjectCacheHandle>;
                        pub fn set_archive_object_cache_bytes(&mut self, cap: u64); }
  impl CompactedCanwu { /* the same two */ }
  ```

  The kernel knows nothing of resource's decoded forms: the value is `Any`, and the inserter reports its decoded
  size. Every view construction site that today carries the provider (SIM `view.rs:89`, `:100-109`,
  `scheduling.rs:992`, `settlement.rs:527`) carries the attachment instead.
- **The contract, in the rustdoc of `get` and `insert`, for any user, CM's included:** only immutable,
  content-addressed objects; insert only after the object's id was checked against bytes the attachment's own
  provider served; and **a cached object answers for a store that has since lost it**. The kernel cannot enforce
  this discipline; resource keeps it by caching filter pages only.
- **The cap is per attachment**, default 128 MiB, and so shared by forks: `set_archive_object_cache_bytes` on a fork
  changes its parent's cap too. It changes no state, so under the continuation gate it needs neither `gated!` nor
  `drop_shadow` (N20).
- **`ArchiveObjectCacheHandle`** is `Clone + Send + Sync` and carries the attachment, provider included, so a host
  call through it reads only its own store.
- **Host lookups that take an explicit store** (`archived_resource_operation_outcome(state, store, key)`,
  `resource_external_completion_participant(run, store, …)` and the rest) **bypass the cache.** A store passed
  separately might not be the run's, and using the run's cache with it would answer from pages that store lacks
  (r4's B9 leak, in host reads). No cached host lookup form is added.

**Resource's use of it.**

- **Filter pages only.** Resource never inserts lookup-index pages, directories, blobs or anything else. Filter pages
  exist only under the opt-in, so **a run without the opt-in never touches the cache and is exactly 0.30.0**:
  `gap_g52`'s failures and its read counts at the provider (`:283-299`) are unchanged.
- **The filter root is read through the store once per scope (S24).** The kernel gives each boundary, each host
  admission call and each detached view its own `ArchiveScopeSlot`, owned by that scope, passed through the view and
  dropped at its end; nothing about scopes lives on the shared cache. **The slot is keyed by the root it holds
  (revision 7, B12):** `ArchiveScopeSlot::get(namespace, id)` and `insert(namespace, id, value)`, the same shape as
  the cache, never shared. Each filter lookup takes the filter root id **from the state it reads at that moment**; if
  the slot has no entry for that id, it reads that root page through the attachment's provider, never the cache,
  checks its id, and keeps the decoded root in the slot beside any other. So a lookup after a close in the same
  boundary walks the new root, never the old one a lookup before the close read (r6's B12: the old root lacks
  exactly the keys just cut, so it would answer `Absent` and admit a duplicate). Two forks running boundaries at once
  on two threads each read their own roots. So an unattached store, a swept head, or a removed or forged filter root
  fails the boundary exactly as an uncached read does, and the provider's read counts are deterministic per boundary:
  one read for each distinct filter root looked up in it (two in a closing boundary that looked up on both sides of
  the close), and none below a root when the cache holds the path.
- **(0.33.0, W1 and G-142 Step 3.) The slot holds more than the root.** Per root id, a `ScopeFilterTree` links the
  decoded interior pages the scope's walks visited (65,536 at most per root), so a later walk in the scope follows
  them without the shared cache; leaves stay on the cache. The shared cache counts the entries its eviction takes
  from the interior clock (`ArchiveObjectCache::interior_sweeps`); each held page records the count at its last
  cache contact, and a held visit touches the cache (a `get`, or a re-insert of a page the cache lost) only when
  that count has moved or the contact left the page's bit clear. Otherwise 0.32.0's `get` would have changed
  nothing, so the cache's entries, reference bits and re-insertions are exactly as in 0.32.0 whatever it evicts
  mid-boundary (W1 fix 2), at the cost of one atomic load per held visit. "Exactly" holds for one thread; with
  forks on other threads sharing the cache it holds up to interleaving, the same cache operations in an order
  0.32.0 could also produce. It rests on interior filter pages staying in the interior tier, which only a host that
  breaks the cache contract (an `ArchiveObjectCache::insert` of another object under a filter page id) could change.
  Per head
  directory id, a `ScopeWindow` holds the directory and the authenticated lookup pages read (8,192 at most per
  directory). One byte budget per slot bounds all of them together (32 MiB); past any cap, lookups take the uncached
  path. Each lookup still takes its root and directory ids from the state it reads, and every held object is
  content-addressed and was authenticated before it was held, so answers are unchanged. Everything held is dropped
  with the slot.
- **The head directory is read through the provider as today**, once per lookup (RES `archive.rs:2746-2749`); the
  cache does not touch it (N22).
- **A page enters only after its id and prefix checks pass** (RES `archive.rs:1672-1698`), so a cached page is
  exactly what the attached store served.
- **Decoded form.** A leaf holds its entries as sorted fixed binary records (16-byte key, 8-byte request digest, a
  flag), about 25 B an entry, searched by binary search. An interior page holds its two child ids. Children are
  found through the cache's map by id, never through direct links, so evicting any page frees it (N17).
- **Eviction** is approximate LRU with a per-entry reference bit, so lookups take a shared lock. Over the cap it
  evicts leaves first and interior pages last; interior pages are about 15-20 % of the decoded bytes. The decoded
  filter is about 35 B a key, so 128 MiB holds about 3.5 million filter keys.
- **Who uses it:** the filter walk of every in-boundary lookup (command admission, settlement, credit batches,
  expiries), below the root. **Who bypasses it:** host lookups taking a store, the restore check, the walkers, the
  audit, the prepare and `store_and_verify`.
- **Relation to §5's per-apply page memo (N17).** That one is a local memo of lookup-index pages inside one horizon
  apply, created and dropped by that apply. It is not shared and is not this cache.
- **The continuation gate (N20).** Under the `continuation-gate` feature the shadow run gets its own attachment
  (`Gate::prepare` and `wrap_provider` attach a `ShadowProvider`, API `continuation_gate.rs:187-197`, `:235-251`), and
  so its own cold cache. On an opted-in, gated `Canwu`, the shadow's filter misses fall through to the host's
  provider (`:97-116`), so provider counts under the feature include them; the gate's module doc (`:34-37`) is
  updated to say so. The accepted case below would make a gated run panic (the run applies, the cold shadow fails);
  the feature is a test tool, and that is the right outcome there. Test 27 and every filter-count assertion run on
  `CompactedCanwu`, which is ungated.

**What it can and cannot change.**

- With an intact attached store, it changes no answer, no settlement and no digest, at any cap, after any eviction,
  whatever else the process did.
- **The one remaining case, accepted by CM Design (ruling 2 of 2026-12-11):** a filter page **below the root** that
  this attachment's store served earlier, and has since lost or corrupted. A lookup served from the cache then gives
  the answer the intact store would have given, so the boundary applies where a fresh process would fail it with
  `InvalidArchive`. Also, a root lost after its scope's read is answered for the rest of that scope (S24). (0.33.0,
  N5:) so are the scope's held window objects and interior filter pages. (R3-N4:) if the cache also evicts such an
  interior filter page mid-boundary, the scope's next held visit re-inserts it from the scope, so later boundaries
  answer it from the cache until it is evicted again (S28), where 0.32.0 failed the boundary at that visit. The
  insert contract still holds: this attachment's provider served the page. A sweep never deletes a reachable page,
  so this needs real store damage.
- **Where the damage is found (S27):**
  - **not** by `check_resource_archive_restore`, which reads the head directory, cut directory, lookup root and
    filter root, nothing below them;
  - **by the strict prefill** on a fresh restore (below), up to the cache's cap: it reads and id-checks every filter
    page while the decoded filter fits, about 3.5 million keys at 128 MiB;
  - **by the offline audit**, `audit_resource_archive_horizon_filter`, beyond the cap.

  CM Design's ruling 1 on revision 6: CM runs the strict prefill inside the fresh restore before keeping a save,
  and again at the 继续 load. That makes the premise of the accepted case true up to the cap. The crate docs and
  the host guide state all of this.

**Prefill (S20, S27, N19; CM Design ruling 3 of revision 5 and ruling 1 of revision 6).**

- `canwu_resource::prefill_resource_archive_filter_cache(cache: &ArchiveObjectCacheHandle, filter_root: &str) ->
  Result<ResourceArchivePrefillReportV1, CanwuError>`, with the handle from `Canwu::archive_object_cache()` (or the
  `CompactedCanwu` form) and the root from `resource_archive_filter_root(run)`.
- **Strict (S27).** It reads each page through the handle's own provider and checks its id and prefix. A missing or
  forged page makes it return `InvalidArchive` naming the page, and nothing below that page is cached. Its rustdoc
  says so. So a prefill that completes is an integrity check of every page it read.
- **Order and bound (N19).** It walks breadth-first from the root and stops when the decoded bytes reach the cap.
  Leaves sit at several depths (about 13-17 at 10^6 keys), so breadth-first does not put every interior page first;
  and an interior page does not say which child is a leaf. So, **below the cap** (up to about 3.5 million keys at
  128 MiB), it reads the whole filter and the check is complete. **Above the cap** it stops there: its work stays
  bounded by the cache's size, the deeper pages, interior ones included, are neither cached nor checked, and the
  report says `complete: false`. The audit covers the rest.
- **It changes no digest.** It only inserts pages that passed their id checks, from the attachment's own store. It
  writes no state, and each scope's root read still goes to the store.
- The handle is `Clone + Send + Sync`, so the host may run it on its loading thread or another, also while
  boundaries run. After a monthly close the same call reads only the pages not yet cached, about 7,000 at 10^6 keys;
  that incremental call checks only what it reads.
- The report gives the pages read, the bytes cached, `complete`, and the time taken.
- **For disk stores (noted only):** a prefill over four threads by subtree would cut its time on a disk store about
  fourfold, with no API change. Not designed further here.

**Expected figures** (estimates, not measured; 10^6 cut keys, about 22,700 leaves and as many interior pages, depth
about 16; one boundary settling 2,048 fresh operation keys; an in-memory store at about 4 µs an object read with its
id check, plus about 1 µs to decode an interior page and about 6 µs a leaf; review r4's warm-up curve):

| State | Added to the boundary, or time taken |
|---|---|
| No cache (revision 3) | about 100-200 ms a boundary |
| Cold cache, boundary 1 after a load, no prefill | about 60-80 ms; then about 38 ms, 23 ms (boundary 5), 13 ms (10), 9 ms (15), 4 ms (40) |
| **Prefill at load, 10^6 keys** (45,000 pages) | **about 0.35 s** on the host's chosen thread; within the 1 s target |
| Prefill at load, 3·10^6 keys (about 136,000 pages, about 105 MB decoded) | about 1 s |
| Prefill after a monthly close (about 7,000 new pages) | about 50 ms |
| **Warm** (after the prefill, or about 40 boundaries without it) | **about 3-5 ms** a boundary (about 1.5-2.5 µs a lookup, 17 map lookups and one binary search), plus one root read |
| Warm, the boundary right after a monthly close, without the incremental prefill | about 10-15 ms once (the close rewrote the top levels), then warm |
| Warm, 10^7 filter keys with the default 128 MiB cap | about 15-20 ms; a 384 MiB cap brings it back to about 3-5 ms |

- **The 10 ms line** is met once warm while the decoded filter fits the cap: up to about 3.5 million filter keys at
  128 MiB, about 290 years at 1,000 cut keys a month but 29 years at 10,000. Above that the host raises the cap,
  about 35 MB a million keys.
- **The 1 s prefill target** is met at 10^6 keys with an in-memory store, at about 0.35 s. A store that reads from
  disk adds its own latency per page: at 20 µs a read, 45,000 reads add about 0.9 s, which would put the prefill at
  about 1.2 s, over the target. Test 25 measures it on a dev box; a figure over 1 s goes to CM Design.
- Test 25 measures the cold sequence after a restore with and without the prefill, the prefill itself and the warm
  figure. A warm figure over 10 ms, or a prefill over 1 s at 10^6 keys, goes to CM Design before the build continues.

**The lookup answer (S3.1; CM Design ruling 1).** It is step A's generic enum with resource's own behind payload:

```rust
// canwu_api (step A): pub enum ArchivedRecordV1<T, B = ArchiveBehindHorizonV1> { Found(T), BehindHorizon(B), Absent }
#[non_exhaustive]
pub enum ResourceArchiveBehindHorizonV1 {
    /// An Outcome or Loss key behind the cut: what the duplicate sites need.
    Filtered { request_digest: Option<String> /* 16 hex; Outcome only */, applied: bool },
    /// Another kind not in the window: archived behind the cut, or never.
    NotInWindow { cut_revision: u64 },
}
pub type ResourceArchivedRecordV1<T> = ArchivedRecordV1<T, ResourceArchiveBehindHorizonV1>;
```

- `Found` is given for anything in the window index, between the cut and the line included. The line governs only
  admission (D8).
- `Absent` is given only when it is exact:
  - no cut has applied; or
  - an `Outcome` or `Loss` key is in neither the index nor the filter.
- Another kind missing from the index after a cut is `NotInWindow`, never `Absent`. So no host is told "never
  archived" about a record that left (the R10 trap).
- The name and shape are step A's, with resource's own `B`. Production and fiscal callers do not change.

**Every duplicate site keeps its answer:**

| Site (RES `plugin.rs`) | `Found` | `BehindHorizon(Filtered)` | `Absent` |
|---|---|---|---|
| Command admission, `archived_operation_outcome` (`356-378`, called at `1179`) | as today: same request gives an empty admission, another gives `IdempotencyConflict` | equal 64-bit digests give an empty admission, otherwise `IdempotencyConflict` | admitted |
| `operation_key_holder` (`461-490`): `operation_key_is_free` `1645-1661`, credit batches `2404-2418`, expiries `3169-3176` | as today | equal digests give `ThisRequestInArchive` (a no-op), otherwise `AnotherRequest` (`OperationKeyTaken`) | `Nobody` |
| `lease_identity_refusal` (`495-522`) | refused iff `Applied` | refused iff `applied` | admitted |
| `loss_identity_refusal` (`614-636`) | refused | refused | admitted |
| participant read (`420-444`) | `Some` | (cannot occur) | `None`; `NotInWindow` is also `None` |

Batch lease members (G-125) settle under their own `Outcome` keys, so each behaves as any other operation.

**Dropped from the WIP:** `resource_archive_key_behind_horizon`, the key-only filter, the
`operation_key_behind_archive_horizon` skip reason, the Q5 membership audit, and the `u64` watermarks (R10).

## 7. Walkers, marking, F372, sweep, restore (S3.3-S3.5, S6, S8, N6)

**Walkers stop at the cut** named by their starting directory:

- `validate_resource_archive_store` (RES `archive.rs:2570`). Counts: commits from the cut, and records behind the cut
  `= cut.behind_record_count`. **Its index check is stale-aware under the limit (revision 7, B11)**, see below;
- `authenticate_reachable_resource_archive_directory` (`:2687`);
- the reachability participant (`plugin.rs:664`);
- production's `resource_archive_chain_counts` (PRD `query.rs:682-720`).

While an advance is open the cut is still `C_{k-1}`, so the walkers keep everything the carry reads from.

**The stale-aware index audit (B11).** Today the audit rebuilds the canonical index from the records its walk saw and
requires the head's `lookup_root` to equal it (RES `archive.rs:2560-2569`, `:2648-2660`). Under the limit the walk
stops at the cut, and the head's index may still hold stale entries of an unfinished prune pass, whose records the
walk never sees (a sweep may have removed them). So, for resource's index under the limit only:

1. read the stored index once and collect its entries with `r` below the cut in force (an entry without `r` as
   `F − 1`, §3): the stale set. **Revision 8 (S36):** a below-cut entry at or before the open pass's cursor, or any
   below-cut entry when no pass is open, is refused: passes walk in key order, a new pass starts at the beginning,
   and no commit writes a below-cut entry, so stale entries can only lie beyond the cursor. So when no pass is open
   this audit is exactly 0.30.0's;
2. every stored entry at or after the cut must equal the window's newest entry for its key, and every window key must
   have one;
3. rebuild the canonical index from the window's newest entries plus the stale set, and require the stored root.

That is exact up to the stale set, which the audit cannot check against records that may be gone; the stale set can
only shrink (prunes) or be replaced at a close. It costs O(index), as today's audit costs O(archive). Because the
prune deletes canonically (§5), the stored index is a function of its entries, so step 3 can compare roots. Without
the limit, and for production, fiscal and force-supply (whose entries have `r: None` and no cut), the exact audit
is unchanged. The checked restores that run it (RES `query.rs:993`, `:1018`, `:1048`; PRD `query.rs:96-101`;
`archive.rs:2687-2693`) therefore accept a save taken mid-prune; test 30 restores through them after a close, after
each prune step and with the pass complete.

**Marking under the limit (R3 a).**

- Lookup and filter pages are marked for the head, queued commits and unacknowledged handles only.
- Directories, blobs, membership and temporal pages are marked from each start back to its cut.

Without the limit, nothing changes.

**F372 (S3.4, step A F4 (a) extended).** The host's rule becomes:

- on finalizing an applied batch, delete its `superseded_lookup_pages` and `superseded_filter_pages`;
- on finalizing a `RejectedStale` or `Abandoned` batch, delete its lookup and filter pages minus
  `live_resource_archive_lookup_pages(head, queued)` and `live_resource_archive_filter_pages(head, queued)`.

The filter mark set includes the pages reachable from an open advance's staged filter root, in the head state and in
each queued commit (revision 6), so a sweep between build steps keeps the staged tree. A step's
`superseded_filter_pages` include the staged pages it replaced.

By step A's induction, once every handle is finalized the host keeps exactly the engine's lookup and filter mark set,
plus, between a close and the month's sweep, the in-force filter pages the advance's build replaced (D34, N27).
Test 12 covers this with a stale batch and an abandoned batch.

**Sweep (S3.5).** Step A's procedure applies unchanged:

- the exclusion: no prepare, `store_and_verify` or enqueue from the handle listing to the last delete;
- stuck `Prepared`, `Verified` and orphan `DurableIngress` handles are finalized as `Abandoned` once no batch is in
  flight;
- the floor is raised and written before anything is deleted;
- `archive_sweep_keep_set(manifest, handles)` refuses while a `Prepared` or `Verified` handle exists.

Resource adds:

- `impl From<&ResourceArchiveRetentionHandleV1> for ArchiveSweepHandle`;
- `resource_archive_floor_key()`, which returns `canwu_resource::RESOURCE_ARCHIVE_FLOOR_KEY`, **its own literal**
  `"canwu-resource/archive"`, in the shape of step A's `canwu-fiscal/archive`. It equals the pin archive's name
  today but is **not defined through `RESOURCE_ARCHIVE_PIN_ARCHIVE`**, so a later change to the pin name cannot move
  it. **Once G-140 ships, this key never changes** (CM Design ruling 1 of 2026-12-11): `ArchiveSweepFloorV1` is not
  versioned, and a renamed key would read as base 1 from an existing floor record, so the restore check would pass a
  save whose commits were swept and the save would fail later, deeper in. A renamed pin archive is safe by contrast:
  the descriptor is part of the plugin's identity, so the restore refuses it. A unit test asserts the literal
  (§11, test 29). No resource floor key ships in 0.31.0: `"canwu.resource.archive"` existed only in revision 3's
  text, and a 0.31.0 floor record, holding only the production and fiscal keys, reads this key as base 1, which is
  right because 0.31.0 never cut the resource archive (review r4, check (b));
- `resource_archive_sweep_floor(run)`, generic over `CanwuRun`. It raises that key to the run's cut revision when the
  run has a cut, and leaves it otherwise.

**The floor and its runs (S8; step A fix C3).** The keep set merges the latest durable save's manifest with the live
run's (R7), so the sweep's floor is the **lower** of the two runs' bases, never the live run's alone:

- the host calls `resource_archive_sweep_floor` on the durable save's run when it writes the save, and keeps the
  result beside that save's manifest;
- at sweep time it calls it on the live run;
- the sweep's floor is `ArchiveSweepFloorV1::lowest([&save_floor, &live_floor])`. A run without a cut counts as base
  1;
- the host merges that into the store floor and writes it durably before deleting anything, as step A says.

So a live run that applied a horizon after the save does not raise the floor past the save's cut, and the latest
save still passes its check.

**Restore and the typed error (S3.3, S8; r2 F3; step A fix C2).**

- `check_resource_archive_restore(run, store, floor)`, generic over `CanwuRun`, so it works on `CompactedCanwu`. Its
  cost is O(1): at most four objects.
  - The save's base is `archive_horizon.cut.revision`, else 1, the same default as step A's
    `ArchiveSweepFloorV1::base`.
  - If `floor.base(resource_archive_floor_key())` is above the save's base, it fails with `ArchiveBehindHorizon`,
    naming both.
  - Otherwise it loads the head directory, the cut directory, the head's lookup root page and the filter root page,
    and, while an advance with a started build is open, its staged filter root (revision 6).
    A missing lookup or filter root page while the floor is above 1 is `ArchiveBehindHorizon`, naming the save's head
    (an earlier autosave with the same cut, whose index was swept). Any other missing or forged object is
    `InvalidArchive`.
  - So last month's save, whose cut is older than today's floor, is refused at load. CM runs this check on every
    load.
- **Who raises `ArchiveBehindHorizon`** on a missing chain object under the limit. All are host-side calls:
  - that check;
  - the reachability participant;
  - `prepare_resource_archive*`;
  - the two lookups, when called by a host;
  - `validate_resource_archive_store`;
  - `authenticate_reachable_resource_archive_directory`;
  - production's `resource_archive_chain_counts`, its exact restore reads and witness creation (site 6);
  - force-supply's `check_resource_outcome` (site 10);
  - `resource_external_completion_participant` for `NotInWindow` (§4).

  Without the floor these cannot tell a sweep from store damage; the check above is the exact answer.
- **Inside a boundary (N6).** A missing chain object cannot occur there legitimately: the window is kept and pins are
  carried. The in-boundary callers of the lookups keep mapping every store error, `ArchiveBehindHorizon` included,
  to `InvalidArchive`, as they do today, so the boundary fails. Production's `fails_boundary` deny-list (PRD
  `plugin.rs:805-818`) is unchanged.
- **The full filter audit** (`audit_resource_archive_horizon_filter`: every page, the count) is an offline host step,
  not part of a restore (S6). It reads the whole filter, about 570 MB at 10^7 cut keys. Restores read only the filter
  root, and every other page is checked by its id on read. **The restore check does not find damage below the
  root** (S27); the strict prefill does, up to the cache's cap (§6), and the audit beyond it.

## 8. Production's input allocation leg, on top of `e-prd-leg` (S9)

`e-prd-leg` (0.31.0, `run-next/handbacks/e-prd-leg.md`) fixes the 0.30.0 restore failure that revision 2 found: an
input's consumed leg, archived by an ordinary commit once its demand closed, could not be read at restore. Its
`validate_resource_input_restore` (PRD `query.rs:541-577` in that worktree) now reads the leg through
`exact_resource_archive_record(AllocationLeg(id))` when it is not hot, and checks
`ResourceAllocationLegVersionV1::from(&leg) == input.allocation_leg` and `status == Consumed`. Its regression test is
`g3_contract.rs` `a_held_input_whose_consumed_leg_was_archived_restores_from_the_resource_archive`.

G-140 builds on that fallback. It does not implement its own. G-140's part:

- **Mapping the horizon answers.** `exact_resource_archive_record` adapts to `ResourceArchivedRecordV1`:
  - `Found` gives the record, checked as `e-prd-leg` checks it;
  - `BehindHorizon(_)` (`NotInWindow`, since a leg is not a filtered kind) gives `ArchiveBehindHorizon` at restore;
  - `Absent` keeps `e-prd-leg`'s refusal text.
- **Pinning the leg.** Production pins every input's `AllocationLeg` (§4), so a held leg is carried, never cut.
- **Witness creation.** Host-side witness creation (PRD `plugin.rs:2561` → `query.rs:602`) goes through the same
  helper, so it gets the fallback and the mapping.
- **Test 18** becomes the horizon case: a held input's leg is carried across a cut, then restored (§11).

`e-prd-leg` moves no semantic hash, by its hand-back. If the integrator moves the production hash for it in 0.31.0,
G-140's production hash move sits on top of that one.

**Witnesses (N3).** A witness behind the cut is accepted when `resource_archive_record_count ≤
cut.behind_record_count`. Its `resource_archive_directory_root` is then no longer authenticated. Safety rests on the
exact input checks, which cover the leg as well as the consumption and the outcome.

## 9. Persistence, replay, fork, tamper

- **Persisted, and omitted while absent:**
  - the root `archive_horizon` (with `advance`) and the limits `archive_horizon`;
  - receipt `revision`, `applied_at`, `head_record_count`, `carry_chunk`, `horizon_refusal` and `dangling_pins`;
  - lookup `r`;
  - directory `horizon` and `carried`;
  - filter pages;
  - descriptor `archive_pin_owner` and `archive_pin_targets`.
- **Formats.** Resource state moves 9 → 10. Kernel formats are unchanged: SNAPSHOT 9, COMMITMENT 9, PAGED 7,
  CHECKPOINT_JOURNAL 6, CONTINUATION 4. The descriptor fields follow the `knowledge_publication_reservation` precedent.
- **Semantic hashes move** for resource, production, economy-reference and force-supply-reference.
- **A 0.31.0 save** is refused (format number and hash).
- **Exact replay.** A horizon commit's apply reads state, the store and, on close, the handlers. The handlers read
  current records only, and the pins are collected in `BTreeMap` order. So a sealed run and its replay settle
  identically before any sweep. Replay across a sweep is given up (Q3).
- **Continuation and restore.** The horizon state, an open advance included, is in the live root, and pins are
  recomputed from state. The restore check is in §7.
- **Fork.** No fork is kept across a sweep (Q4).
- **Tamper:**
  - forged filter or lookup pages fail their content ids on read;
  - a malformed filter entry or page fails the loader;
  - a forged carried record fails its blob id and lookup, and the enqueue check and the audit compare it with its
    source;
  - a forged line or cut fails the receipt checks;
  - a missing pinned record fails the owner plugin's restore with `ArchiveBehindHorizon`.

## 10. Interactions with the 0.31.0 packages

- **G-125 (format 9):**
  - format 10 sits on top of it;
  - batch members are ordinary `Outcome` keys;
  - batch books name member keys only while the lease is live, and members settle hot, so they need no pin;
  - carried records never take hot room, so the 16 reserved terminal records are unaffected.
- **G-122:**
  - maintenance runs before the expiry sweep;
  - a sweep expiry writes no outcome, so there is nothing to filter;
  - the expiry wake is pending ingress;
  - the sweep's room rule is unchanged.
- **G-139:**
  - `graft_live_root` destructures `ResourceState` exhaustively, so the new field must be copied, and it fails to
    compile until it is;
  - carried records never enter hot buckets, so a horizon commit's changed-bucket count equals that of an ordinary
    commit with the same selection.
- **`e-prd-leg`:** §8. It edits production `query.rs` and `g3_contract.rs` only. G-140 edits the same function's
  callee (`exact_resource_archive_record`), so G-140 merges after it.

## 11. Tests (named; compile-only per the rules)

All run on `CompactedCanwu` unless noted, each copy with its own store. Files:

- `canwu-resource/tests/gap_g140_resource_archive_horizon.rs` (R);
- `canwu-production/tests/gap_g140_production_pins.rs` (P);
- `canwu-economy-reference/tests/gap_g140_force_externality_pins.rs` (F), which needs both reference integrations;
- `canwu-sim/tests/archive_pin_hook.rs` (K);
- crate-internal unit tests (U).

"Carried" below means: the test asserts that the key's record was behind a cut, and that a horizon commit's
`carried` listed it (S13).

**Row acceptance:**

1. **The growth acceptance, two arms (R; B8, S18).** CM Design's line: the 12-month mean at most 5 % at half
   outcomes and at most 6 % at all outcomes, both counted with 64 B per stored object; the worst month printed; any
   month over 15 % fails. Growth is defined as in §12.
   - **The arms:**
     - `the_resource_store_levels_off_past_the_horizon_at_half_outcomes`: a mix of credits, allocations (demand,
       reservation, leg, consumption, outcome), losses, G-125 batch leases, expiring G-122 demands, transfers and a
       long facility project, tuned so that `Outcome` and `Loss` keys are about half the archived records. It
       asserts the measured share is in `[0.4, 0.6]` and prints it. Limit 5 %.
     - `the_resource_store_levels_off_past_the_horizon_at_all_outcomes`: credits and expiries only, so every archived
       record is an `Outcome`. Limit 6 %.
   - **Setup, both arms:** 36 months, `H` = 6 months, an advance each month at the default cut, the step budget of 1,024 records, 8 MiB read and 2 MiB write, a
     constant rate of at least 1,000 filter keys a month. Each month: the advance's steps, **prune steps after the
     close until the pass is done** (B14, the host's duty), F372 drops, a release, a continuation checkpoint, the
     manifest, the floor, the keep set and a sweep.
   - **Counting:** the stored bytes of the resource archive namespaces, plus 64 B for every stored object in them.
   - **Asserts, both arms:**
     - **the first month after the first cut**, found as the first month-end save after a moved cut, whatever month
       that is (revision 8, S37; month `H + 2` in this schedule), is at most 15 % of the pre-horizon mean, asserted
       and printed on its own (CM Design's note on revision 7); review r6's and r7's models give 2.3 % at half
       outcomes and 4.5 % at all with the prune done before the save, and 19.2 % and 21.5 % without it. The schedule
       opens each advance right after the month-end save, so each cut removes whole months (§5's second condition);
     - every month from that save on is at most 15 % of the pre-horizon mean;
     - **every month-end save holds no stale index entry** and no open prune pass (B14);
     - every 12 consecutive months from that save on average at most the arm's limit;
     - **the long-run extrapolation** (see below) is at most the arm's limit;
     - the transient (S11, B13): after each horizon batch's F372 drops the lookup namespace equals the manifest's
       marked lookup pages, and the filter namespace equals its marked filter pages plus, between a close and the
       month's sweep, the in-force pages the advance's build replaced (left to the sweep, §5); after each sweep both
       equal the marks exactly.
   - **Prints, both arms:** the pre-horizon bytes per archived record `b` (with the 64 B), the filter's bytes per key,
     the `Outcome`/`Loss` share, the worst 12-month mean and the worst month as ratios, the extrapolated ratio, and
     ΔP (S18; N15): the month-over-month change in the number of archived pinned keys, in the window and carried.
     (Pinned records behind the cut are 0 after every applied close, by the invariant, so they are not the measure.)
   - **The long-run extrapolation (B8).** Thirty post-horizon months at 1,000 keys a month reach only about 30,000
     filter keys, where the worst 12-month mean is about 62 B a key with overhead. The long-run worst, 69-75 B, comes
     only after about 250,000 keys (review r3). Test 1 cannot run that long, so it asserts the extrapolation instead,
     resting on **its own measured filter bytes** (S23):
     - `f₁` = test 1's measured filter **flow** per cut key (N22), **net, after the month's sweep** (CM Design
       ruling, G-140 run 4 point 1, 2026-12-11): in each 12-month window, the change in the filter namespace's
       stored bytes measured after each month's sweep (plus 64 B per object) over the keys added; the worst window.
       Net growth, not the pages written: copy-on-write rewrites a touched leaf and its path whole (about 1.2 KB a
       key at test 1's scale), and the sweep deletes the replaced pages; the test prints that gross flow beside it;
     - `ρ` = the ratio that the crate's own filter code (the same insert, split and page encoding, run in-test on
       keys from a fixed seed, as test 24 runs it, net of the pages each batch replaces) gives between its long-run
       worst 12-batch mean and its worst 12-batch mean at test 1's cumulative key count: about 69.8 / 61.6 ≈ 1.13;
     - the extrapolation is `(filter keys a month × f₁ × ρ + the measured non-filter growth a month) / (records a
       month × b)`.
     - **A guard on the store path (N22):** the test runs the crate's filter code in memory on **test 1's own cut-key
       sequence, in the same monthly batches**, and asserts that `f₁` is within 3 % of that code's worst 12-batch
       mean. Using the same keys removes the seed variance. A regression only in the store path, such as a page
       marked live that should not be, fails here, where revision 4's constant 72 B would not have moved.
     - If the all-outcome arm's extrapolation is over 6 % in the build, the figure goes to CM Design; the limit is
       not relaxed.
   - **The long project (S18)** holds a fixed set of inputs after month `H`, so ΔP is 0 from then on, and the test
     asserts that it is: the count of archived pinned keys stops changing once the project's inputs are fixed and
     carried.
2. **`a_duplicate_behind_the_horizon_is_refused` (R).** Behind the cut:
   - another request reusing an operation key gets `IdempotencyConflict` at command admission;
   - the same reuse reaching settlement through adapter ingress, which skips command admission, gets an
     `OperationKeyTaken` skip;
   - a reused loss identity gets `IdempotencyConflict`;
   - a credit batch with one such key is refused whole.
3. **`a_sibling_rejected_lease_start_behind_the_horizon_is_still_admitted` (R).** Paired with
   `an_applied_sibling_lease_start_behind_the_horizon_is_still_refused`. Both siblings are behind the cut, one
   rejected and one applied.
4. **`a_same_request_resend_behind_the_horizon_stays_a_no_op` (R).** For a plain operation and for a G-125 batch
   member, a same-request resend is an empty admission, as §6's table makes it and as 0.31.0 treats a hot one
   (CM Design's D5). It asserts no skip, no event, and also:
   - no second outcome;
   - an unchanged `state_revision` and root digest.
5. **`a_restore_after_a_sweep_equals_one_before_it` (R).**
   - The latest save passes `check_resource_archive_restore` before and after the sweep (S8).
   - The latest save is restored from the store before and after the sweep. Asserted equal: the state hash, the
     checkpoint hash, and the answer for every pinned key and a sample of filter keys.
   - The live run applies another horizon after the save; the sweep's floor is the lower of the save's and the
     live run's; the latest save still passes (step A C3).
   - Last month's save, restored after this month's sweep, fails with `ArchiveBehindHorizon`.
   - An earlier autosave with the same cut but an older head, whose lookup root page was swept, fails with
     `ArchiveBehindHorizon` (step A C2).
   - A save that never cut passes against a floor of 1.

**Hook and horizon:**

6. **`a_horizon_close_missing_a_pin_is_stale` (R).** Reached through public paths (S13):
   - `PinNotCarried`: a test plugin's system at phase 6 or earlier of the applying boundary pins a record behind the
     target cut without the admission check, after the closing commit was enqueued. Resource's lifecycle runs at
     phase 7 (RES `plugin.rs:989-992`), so the close sees the pin. The record is in the pre-commit index with
     `r < C_k` and not in the chunk, so the commit is stale with `PinNotCarried` naming the key and holder (B7). The
     host re-prepares, the next chunk carries the record, and the advance closes; that close's `Committed` receipt
     has `dangling_pins` 0 (N16: a `RejectedStale` receipt carries only `horizon_refusal`).
   - `PinsUnavailable`: a test handler fails only at apply. It reads its own record, which a test command changes
     without moving the resource root.
7. **`a_pin_made_in_the_line_boundary_is_carried_by_the_next_advance` (R).** A test plugin first holds an already
   archived record, checked through `resource_archive_pin_admissible_in_view`, in phase 7 of the line's boundary. The
   next advance carries it.
8. **`admission_refuses_a_new_pin_behind_the_line` (R).** In a boundary after the line.
9. **`a_chain_from_before_activation_ages_from_activation` (R).** It activates a root with an archive head and
   undated receipts. A forged `archive_horizon` in that root is refused at activation, which is the only refusal
   activation can give (step A's Decision 3).
10. **`without_the_opt_in_nothing_changes` (R).** Compared with literals recorded from 0.31.0 (S12):
    - every archive store object, byte for byte, and the manifest marks;
    - the root's fields other than `format_version`, by the root re-encoded at format 9;
    - descriptor bytes are excluded, because they move (§2).
11. **`a_horizon_is_refused_while_a_handle_is_open` (U).** It calls `apply` on a state holding a handle (S3.7; r2 A7).
12. **`the_manifest_marks_only_the_window_and_agrees_with_host_drops` (R).** With a stale batch and an abandoned batch,
    and the lookup and filter pages of the extended F372. Revision 7 (B13): during an advance the marks hold the
    filter in force and the staged tree; after a close and before the sweep the store also holds the replaced
    in-force pages, unmarked; after the sweep store and marks agree.
13. **`exact_replay_of_a_sealed_run_with_horizon_commits` (R, on `Canwu`).** Includes a two-chunk advance.
14. **`a_long_facility_project_restores_across_sweeps` (P).** Witness, inputs (leg included), outputs and the
    participant acknowledgement, across three horizons. Each held key is carried.
15. **`archive_pin_registration_is_checked_and_part_of_the_descriptor` (K):**
    - registration refusals, including two owners;
    - a restore with the participant dropped is refused;
    - a handler reading another plugin's state gets `UndeclaredStateRead`;
    - a non-owner calling `archive_pins` gets `UndeclaredStateRead`;
    - **production alone (B6):** `Canwu::new_with_plugins(_, _, &[&ProductionPlugin])` activates, runs a boundary,
      and restores from a snapshot and a continuation; its participant is never called;
      `unowned_archive_pin_targets()` lists `(canwu-production, canwu-resource/archive)`, and `archive_pins` on that
      archive fails with `InvalidInput`;
    - **registration order (S17):** `&[&ProductionPlugin, &ResourcePlugin]` and the reverse order both collect
      production's pins at a close, and `unowned_archive_pin_targets()` is empty;
    - **names (S17, S22),** each refused with `InvalidPluginRegistration` at the `register_plugin` call that makes
      the second member of the pair, in both orders, and the same on rehydration:
      - a participant naming `canwu-resource/archve` while resource is registered;
      - an owner name that does not start with `"{plugin}/"`; a name without a `/`;
      - **plugin `canwu` declaring `canwu-resource/archive`** as its owned archive: refused, because the name does
        not start with `"canwu/"` (revision 4's rule without the slash let it through);
      - plugins named `a` and `a/b` (plugin names may contain `/`): a participant naming `a/b/x` is checked only
        against `a/b` (`owner_of` takes everything before the last `/`), accepted when `a/b` owns it and refused when
        `a/b` is registered without owning it, whichever of the three registers first;
      - no error ever surfaces from `advance_to` or an ingress call: every name check runs at registration.
16. **`a_full_filter_leaf_fits_its_page_and_loads` (U).** 64 `Outcome` entries at a 122-bit prefix (N4), encoded in
    at most 4 KiB, loaded and found. A 65th entry splits the leaf in two. A malformed entry, a page deeper than 128
    bits and an interior page with two `null` children are refused.
17. **`a_carry_larger_than_one_commit_is_written_in_chunks` (R; B4, S14).**
    - Setup: advance `k−1` carries 16,384 long-held pinned records into one of its commits, revision `h`, whose
      selected prefix also holds 85 pinned inputs. Revision `h` therefore holds 16,469 pinned records, more than one
      commit holds.
    - **A legal cut past `h` (S14).** `h` is a commit of advance `k−1`, so it lies after `L_{k−1}`, and advance `k`
      cannot cut past it. The test advances monthly at the default cut until the first advance `j` whose previous line
      `L_{j−1}` is past `h` (at least `H` after `h`), and opens `j` with the smallest cut past `h`, `C_j = h + 1`. That
      is legal because `C_{j−1} = L_{j−2} ≤ h < h + 1 ≤ L_{j−1}`.
    - It reads `R` from the pin set and the pre-commit index and asserts `|R| ≥ 16,469`. `R` may also hold pinned
      records in `[C_{j−1}, h)`, so the count is measured, not assumed. The limits are the defaults: 16,384 records,
      no byte limit.
    - Asserts (S21: source order, by the pre-commit entry's `r`, then `blob_id`, then `ordinal`):
      - chunk 1 is the first 16,384 keys of `R` in source order, does not close, and leaves the cut where it was;
        `advance.chunks` is 1;
      - an ordinary commit applies between the chunks;
      - chunk 2 is the rest of `R`, in source order, and closes; the cut moves to `h + 1`. Chunk 2's carried keys
        that chunk 1 left in revision `h` come from at most one source blob that chunk 1 also read;
      - every pinned key answers `Found` after the sweep, and each was carried.
    - **Between the chunks** (each case in its own copy of the run):
      - a pin dropped between the chunks leaves `R`, and the close still applies;
      - a pin released and taken again on a record still behind `C_j` is refused by admission, as that operation's
        recorded refusal;
      - a new pin on a record chunk 1 carried is admitted, since its `r` is now after `L_j`;
      - **a save, a sweep and a restore between the chunks:** the restored run has `advance` set, passes
        `check_resource_archive_restore`, and finishes the advance with chunk 2. This is the only test of an open
        advance across a continuation.
    - With the default budget (no byte limits) the first step also does the whole filter build, so chunk 2 closes.
    - A second run with 2,048 records closes after `⌈|R| / 2,048⌉` carry chunks. A third, with 2,048 records and
      `max_read_bytes` of 2 MiB, closes within the bound of §5 and asserts that each source blob's keys of `R` are
      carried by one chunk, except where `max_records` splits a blob (S26). A fourth holds one source blob larger
      than the read limit: it is carried whole by one chunk, read once at prepare and once at enqueue.
18. **`a_held_input_leg_carried_across_a_cut_restores` (P; S9).** On top of `e-prd-leg`: a project's input leg is
    archived, carried across a cut, swept behind, and the project restores. A leg left out by a forged pin set makes
    the closing commit `PinNotCarried`.
19. **`a_settled_execution_kept_in_the_root_restores_across_three_horizons` (P).** Output outcomes and the
    participant, each carried (B1).
20. **`a_force_externality_waiting_past_two_horizons_settles` (F).** The economy root's outcome slots stay full while
    two horizons pass. The externality's keys are carried. When a slot frees, the externality settles and no
    boundary fails (B1).
21. **`the_line_is_the_head_when_every_commit_is_older` (R).** The self-line (S3.6).
22. **`a_holding_admitted_two_commits_stale_is_refused_at_settlement` (R).** S1: a host-side check passes, two horizon
    commits apply before the command settles, and settlement refuses it. It uses a test plugin and a command due
    after two horizon commits.

**New in revision 3:**

23. **`forged_horizon_commits_are_refused_in_apply` (U; S13, N5).** `apply` is called with forged verified commits.
    The canonical enqueue check would recompute them, so these cases cannot be reached through public paths:
    - `CarriedNotBehindCut`;
    - `LineMisplaced`, including a `RejectedStale` receipt standing at the line's revision;
    - `CutMisplaced`;
    - `AdvanceMisplaced`, opening while an advance is open and continuing while none is;
    - a line at revision 1, which needs no receipt of revision 0;
    - **B7:** a closing commit whose pre-commit index holds a pinned key with `r < C_k` that the chunk does not carry
      gives `PinNotCarried`, not a `dangling_pins` count; the same pin carried passes; a pin whose key is in no index
      and not hot is counted as dangling and passes.
24. **`the_filter_growth_per_key_does_not_wave` (U; B5, B8, N9, N14).** It builds and encodes pages with the crate's
    own filter code (the insert, split and page encoding the closing prepare uses), on keys from a fixed seed.
    Counted with 64 B per stored object:
    - **Shape (N9, N14):** after every batch, every interior page has exactly two child slots, each child's prefix
      extends its parent's by one bit, and **a page is interior if and only if more than 64 keys share its prefix**.
      That rule is order-independent. It fails any fan-out above 2, the 4-way rule included, and the "double split"
      (an overflowing leaf split two bits deep at once), which revision 4's wording passed (review r4). Checking per
      batch, not per insert, keeps it linear.
    - **Long run, 1,000-key batches:** 400,000 keys from a fixed seed; every batch at most 80 B a key, every 12-batch
      mean at most 72 B. Prints bytes per key.
    - **Long run, 100-key batches:** 60,000 keys; every 12-batch mean at most 77 B. Prints bytes per key.
    - Review r3 measured 69.1-69.8 B and 70.3-74.9 B on three seeds, and review r4 69.1-70.3 B and 70.3-74.9 B on
      eight. Test 1's extrapolation takes its ratio `ρ` from this same code (S23).

**New in revision 4 (code-phase performance tests, in `benchmarks/performance-harness`, release build, outside the
workspace):**

25. **`resource-filter-profile` (S19, S20; CM Design rulings 1 and, of 2026-12-11, 3).** A filter of 10^5, 10^6 and
    3·10^6 cut keys; boundaries each settling a 2,048-item credit batch of fresh operation keys. It measures the
    time the duplicate checks add over the same boundary without a horizon:
    - no cache;
    - **the sequence after a restore without the prefill:** boundaries 1, 2, 5, 10, 15, 20, 40 and 100;
    - **the prefill** at load: its time, pages read and bytes cached, on an in-memory store and on a file store;
    - the same sequence after the prefill;
    - warm, and the boundary right after a monthly close, with and without the incremental prefill.

    It prints them beside each other, and the cache bytes. A warm figure over 10 ms at up to 3·10^6 keys with the
    default cap, or a prefill over 1 s at 10^6 keys, goes to CM Design before the build continues.
26. **`resource-archive-profile` extended (S16, S21, S25; CM Design rulings 2, 4 and revision 6's ruling 2).** The
    enqueue of each step of whole advances, on the caller's thread (prepare, enqueue recompute, `store_and_verify`),
    with the bytes written and read:
    - carries with source records 27 per blob (dense) and one per blob (scattered, at 30 KB and at 280 KB blobs), at
      1,024 and 2,048 records;
    - **a whole monthly advance with its prune pass** at scale A (2,000 leaving records and 1,000 filter keys a month,
      a filter of 10^6), **at the stated limit of §5** (revision 8, S38: about 3,000 filter keys a month at half
      outcomes with carries 3.5 times the leaving records, and about 11,600 with little carry), each **with dense and
      with scattered carries** (one carried record per 30 KB source blob), **at CM's measured rate**, and **the second
      advance after a six-month pause** (the large one), each with no byte limits and with the suggested CM budget
      (1,024 records, 8 MiB read, 2 MiB write). Revision 7's scale B is withdrawn;
    - it prints every step's time, the slowest step, the closing step's time, the prune steps and their bytes a
      pruned entry, and **the steps per advance (with its pass) against 30 boundaries a month, at scale A and at the
      limit**, beside §5's formula; a run at the limit that needs more than 28 steps goes to CM Design. **Its headline
      figure is horizon steps a month** (advance, close and prune pass together, with and without the 1-2 ordinary
      commits), since CM's STOP rule counts steps a month (it trips above 14), not filter keys (CM Design's note on
      revision 8); the keys and records a month are printed beside it; With the
      suggested budget the slowest step over 100 ms (outside an oversized unit) goes to CM Design before the build
      continues;
    - it prints the source blobs read over a whole multi-chunk scattered advance, which source order keeps near the
      number of distinct source blobs.

**New in revision 5:**

27. **`the_filter_cache_is_per_store_and_never_serves_a_missing_root` (R; B9, B10).** On `CompactedCanwu`
    (ungated, N20), with a provider that counts loads by namespace.
    - **Warm run A (B10).** A is opted in, prefilled, and has read its filter root in earlier boundaries, so the
      root is in its cache. Then, each case in its own copy of A's store:
      - **root removed:** A's next boundary that looks up a fresh key fails with `InvalidArchive`, with **exactly one**
        filter-page load at the provider (the missing root) and none below it;
      - **root forged** (right id, wrong bytes): fails the same way, with the same single load;
      - **root back:** the boundary applies.

      A build that serves the root from the cache applies these boundaries, so it fails here.
    - **A fork F of A**, sharing A's cache: every F boundary that looks up a fresh key loads **exactly one** filter page
      at the provider (its root) and none below it, counted per fork (N25); with the root removed or forged **in the
      shared store** while F runs (a fork cannot have its own store and share A's cache), F's boundary fails the same
      way, while A's cache stays warm. (Revision 5's "no new filter reads" assertion asked for the bug
      and is withdrawn.)
    - **Two forks on two threads (S24):** A and F each run a boundary at the same time, many times; each boundary
      loads its own root exactly once, counted per thread, whatever the interleaving.
    - **The cross-run guard:** run B is restored in the same process from a copy of A's save. With B's store lacking
      the filter root, or holding a forged one, B's boundary fails, with the same provider counts as in a fresh
      process, although A's cache holds every page; with an intact store it applies, and its digests equal A's.
    - **A no-store regression guard:** B with no store attached fails its boundary at the head directory, before the
      filter (RES `archive.rs:2746-2749`). Labelled as such; it guards the attachment, not the cache.
    - **Host lookups (S28):** `archived_resource_operation_outcome` called with a store lacking a leaf that A's cache
      holds fails, so host lookups never read the cache.
    - **The cap:** under the cap set by `set_archive_object_cache_bytes`, the decoded bytes never pass it after
      evictions; on a fork, the call changes the shared cap.
    - **The accepted case (CM Design ruling 2):** in run A, a filter leaf below the root is removed from the store
      after A cached it. A's next lookup answers from the cache and the boundary applies; a fresh restore of the same
      save, with a cold cache, fails that boundary. The test asserts both, so the accepted difference is pinned down.
    - **The strict prefill (S27):** on that damaged store, a fresh restore's prefill returns `InvalidArchive` naming
      the leaf; with a forged leaf the same; and nothing below a failed page is cached. On an intact store it reports
      `complete: true`. With a cap below the decoded filter it reports `complete: false` and stays under the cap.
28. **`gap_g52` stays unchanged (R; B9).** `gap_g52_resource_archive_lookup.rs` keeps its 0.30.0 assertions: the
    read counts at the provider for a miss (`:283-299`) and the boundary failure on a missing or forged lookup page
    (`:333-353`), with no edit beyond the lookup answer's new type (§2). A copy of its missing and forged cases runs
    on a run with the opt-in and a warm filter cache, with the same counts and failures, since lookup pages are never
    cached.
29. **`a_floor_record_written_by_hand_refuses_a_swept_save` (R; N13, N21).** The persistence contract of the floor
    key, not a constant check: it deserializes an `ArchiveSweepFloorV1` from a hand-written JSON literal holding
    `"canwu-resource/archive": 5` and the fiscal key, and shows that `check_resource_archive_restore` refuses a save
    cut at 3 with `ArchiveBehindHorizon`, and passes one cut at 5. A renamed key would read as base 1 and pass the
    first save, so the test fails. A comment says the key must never change after G-140 ships (D18).

**New in revision 6:**

30. **`a_close_in_steps_changes_no_answer_until_it_closes` (R; S25).** With a budget small enough that an advance
    takes at least six steps (carry, build and prune split across commits, ordinary commits between them):
    - after every non-closing step, every key in a fixed sample (keys behind the target cut, carried, in the window,
      in the old filter) answers exactly as before the advance opened, and the root's cut and filter root are
      unchanged;
    - the closing step changes the cut and the filter root together, and from it on the sample answers as a
      revision-5 single close would;
    - every step's written and read bytes stay within the budget, except a step whose one unit is larger than the
      budget, which takes that unit alone;
    - a save, sweep and restore between two build steps restores with the build cursor and staged root, passes the
      restore check (which loads the staged root while an advance is open), and finishes the advance;
    - an exact replay of the run (on `Canwu`) gives the same digests at every boundary;
    - after the close, stale index entries answer through the filter, and prune steps remove them without changing
      any answer;
    - forged steps (unit, through `apply`): a build whose `from` is not the cursor is `BuildMisplaced`; a close with the
      cursor short of `C_k` is `BuildIncomplete`; a pruned key whose entry is not stale is `PrunedNotStale`; a build
      or carry with no advance open is `AdvanceMisplaced`; a prune walk not starting at the pass's cursor is
      `PruneMisplaced`; more than 16,384 pruned keys is `PruneExceedsCommit`.
    - **Added in revision 7 (S32), to catch B11-B14:**
      - **the oracle (revision 8, S35):** it first asserts both runs' heads equal before the cutting advance opens
        (review r8, N34: a small budget can trim a no-move step's `selected`). A second run on the same inputs with no
        byte limits closes in one step and
        prunes in one. The cross-run comparison stops at **the first cutting advance**, where both runs share the
        leaving range and the cut (later heads, lines and cuts differ, since each budgeted step archives a receipt and
        later blob ids commit to different prepare roots). There every sampled answer (not receipt keys) is equal, and
        so are the filter root and count (the build is a function of the leaving range, S31). **Lookup roots are not
        compared across runs.** Canonical deletion (B11) is checked inside the budgeted run: once its pass ends, the
        exact 0.30.0 audit with no stale tolerance passes, so the stored index root equals the canonical rebuild of
        the window (S36 makes that the audit's own rule with no pass open);
      - **the sample, explicit:** keys behind the target cut of a filter kind (`Found` before the close, `Filtered`
        after) and of another kind (`Found`, then `NotInWindow`); carried keys; a key built into the staged filter and
        then carried; stale entries of the previous advance; keys archived only after the open, which are left out of
        "as before the advance opened";
      - answers are checked through boundaries too (a duplicate refused at settlement and at command admission), since
        host lookups bypass the cache and the slot;
      - **restores (B11):** through the checked wrappers (`from_resource_snapshot_json_with_archive_store`,
        `from_resource_checkpoint_journal_with_archive_store`, `validate_resource_runtime_with_archive_store`,
        production's restore validation) right after a close, after each prune step and with the pass complete; and a
        forged stale entry at or after the cut fails the audit; **S36:** a forged root with `prune: None` and one stale
        entry is refused, and so is a stale entry at or before an open pass's cursor;
      - **F372 (B13):** drops after every step, then a fresh restore and a strict prefill, both between two build
        steps and after the close; both pass;
      - **a closing boundary (B12):** a test plugin's phase-6 system looks up a filtered key before the close; after
        the close in the same boundary, a re-sent request whose key left at this close is refused (an
        `OperationKeyTaken` skip at settlement, `IdempotencyConflict` on the command path); the boundary loads the
        filter root exactly twice. With an ingress journal, commands are admitted at the start of the boundary, before
        the close (SIM `settlement.rs:139-166`), so the `IdempotencyConflict` half answers from the old index whatever
        the slot does; it is kept, but **the settlement skip is the B12 check** (revision 8, N29);
      - **a fork mid-build** whose two branches both finish, with no F372 drop on either while the other lives;
      - **`selected` with `n` = 4,096 (S30):** the advance still closes within the bound of §5;
      - **the host's prune (B14):** with prune steps run after the close, the month-end save holds no stale entry;
        a prune-only step with no advance open applies (S33); `resource_archive_horizon(run)` reports the pass open
        after the close and `None` for it once the walk ends, and the prepare with `open: false` then returns
        `Ok(None)` (S34); a horizon commit with no advance and no pass open is `PruneMisplaced`; a prune walk whose
        `from` is not the cursor, or with a pruned key outside `(from, to]`, is `PruneMisplaced`, and one that skips a
        stale entry in `(from, to]` fails the enqueue (N28);
      - **S29:** a root activated with an archive head refuses a target cut below `first_limited_revision` with
        `CutMisplaced`, and its entries without `r` are pruned after the first cut past it;
      - **B15 (revision 8), on that root:**
        1. **a checked restore before the first moving cut** passes (the pre-activation entries read as `F − 1`, at or
           after the cut 1, so they are window keys, not stale);
        2. **each no-move close opens no pass and prunes nothing:** after it, a pre-activation `Outcome` key looks up
           `Found` and a duplicate of it is refused, and a pre-activation key of another kind is `Found`, not
           `NotInWindow`; the same answers and the refused duplicate are checked again after the month's prune
           steps and sweep (review r8, N34);
        3. **a pinned pre-activation record is carried at the first moving cut** (it is in `R` at `F − 1`), the close
           passes the pin check, and the holder restores after the sweep;
      - the replay copy runs without F372 drops or sweeps (step A's Q3).

## 12. Cost, bytes per key, and what "growth" means (B3, B5, S6)

**Growth, as the release notes use it.** The net change in the total stored bytes of the resource archive namespaces
of the swept store, between two consecutive month-end durable saves, each taken after that month's sweep, under the
extended F372 drops. "Before the horizon" is the mean over the months before the first moved cut. "After" is every
month from the first month-end save after the first moved cut on (revision 8, S37; revisions 1-7 started at the
second cut, which left out the month test 1 now asserts). The figures assume the two conditions of §5: the prune pass
ends before each month-end save, and each cut removes whole months. Bytes written and dropped within a month are not growth (see transient below).

**The acceptance (CM Design, revisions 3 and 4).** With 64 B counted for every stored object:

- the mean growth over any 12 consecutive months after the horizon is at most **5 %** of the growth before it at
  half outcomes, and at most **6 %** at all outcomes;
- the worst single month is printed beside it, and **any month over 15 % fails**.

**These hold only for a host that saves after the prune finishes** (CM Design's note on revision 8). The 15 % worst
month and the 5 % / 6 % 12-month means are measured, asserted and promised only for a host whose every month-end
durable save follows the end of the open prune pass (`resource_archive_horizon(run)` shows no pass open), and whose
cuts remove whole months (§5). A host that saves with a pass still open is outside the line: always doing so reads
about 19-22 % in the first month after the first cut and about 6 % on the all-outcome mean. CM's month-end autosave
runs the remaining prune steps first (CM Design, revision 8).

Test 1 asserts this line in two arms (§11).

**Bytes per filter key, pages included, in the binary trie.**

- A full `Outcome` entry is 52 B and a `Loss` entry 36 B.
- Leaves split in half, so they fill to about ln 2 ≈ 0.69 of the cap, about 44 entries.
- A leaf's envelope (about 26 B plus a prefix of about 20 bits) adds about 1 B per key.
- One interior page (about 190 B) per leaf adds about 4 B per key.
- So an `Outcome` key costs about **57 B** on average, and about 59 B with 64 B per object. A `Loss` key costs about
  41 B.

**Simulated month by month, by rate and run length (N10).** Scratchpad Python, the encoding above, uniform 128-bit
keys; my runs for revision 3 and review r3's `trie_r3.py`, which agree within 1 B. Bytes per filter key added in a
month, bare, and with 64 B per object in brackets:

| Split rule; keys a month; run length | Worst 12-month mean | Worst single month | Long-run mean |
|---|---|---|---|
| Binary; 1,000; 400 months | 63 B (69-70 B) | 66 B (74-76 B) | 57 B (59 B) |
| Binary; 300; 120 months | 61 B (69-70 B) | 68 B (75-78 B) | 57 B (59 B) |
| Binary; 100; 120 months | 64 B (67-71 B) | 79 B (76-96 B) | 57 B (59 B) |
| Binary; 100; 600 months (review r3) | 66 B (70-75 B) | (83-96 B) | 57 B (59 B) |
| Binary; 30; 600 months (review r3) | (74-77 B) | (109-131 B) | |
| Binary; 10; 600 months (review r3) | (77-86 B) | (153 B) | |
| 16-way (revision 2); 1,000; 400 months | 135 B (188 B) | 146 B (207 B) | 70 B (81 B) |

At a low rate a month holds few splits, so their count varies more. The absolute bytes are then small: 100 keys at
96 B is under 10 KB a month. The long-run worst figures appear only after about 250,000 keys; test 1's 36 months reach
about 30,000, where the worst 12-month mean is about 62 B with overhead. That is why test 1 also asserts a long-run
extrapolation, and test 24 pins the long-run bound (B8).

**The ratios** against review r3's long-run figures with 64 B per object, and a pre-horizon growth of 1.3 KB per
archived record:

| Keys a month; run length | 12-month mean, all outcomes (line 6 %) | 12-month mean, half (line 5 %) | Worst month, all outcomes (line 15 %) |
|---|---|---|---|
| 1,000; 400 months | 5.3-5.4 % | 2.7 % | 5.8 % |
| 300; 120 months | 5.4 % | 2.7 % | 6.0 % |
| 100; 600 months | **5.8 %** | 2.9 % | 7.4 % |
| 30; 600 months | 5.9 % | 2.9 % | 10.1 % |
| 10; 600 months | **6.6 %** (fails) | 3.3 % | 11.8 % |

- **Half outcomes** pass with a wide margin at every rate.
- **All outcomes** pass at 30 keys a month and more, with 0.2-0.7 percentage points to spare. Below about 20 keys a
  month the 12-month mean fails 6 %, on under 1 KB of filter growth a month.
- **The worst month** stays under 15 % in every case.
- **Which workload is all outcomes.** A run of plain credits and expiries only. Every operation that moves a resource
  also writes demands, reservations, legs and consumptions, so real mixed runs sit near the half row.

**The baseline: the all-outcome margin depends on the bytes per archived record (`b`).** 1.3 KB is VOL's figure for
a rejected outcome (VOL:398, :446-453). It is not a bound in either direction:

- an applied credit outcome carries no rejection text, so it is probably smaller;
- larger commits spread their per-commit pages over more records, so `b` falls as commits grow. Revision 3's "larger
  commits cost more, so these are upper bounds" was wrong, and is withdrawn.

The 6 % all-outcome line therefore needs, at the worst 12-month mean `w`:

| `w` (with 64 B per object) | Where it comes from | `b` needed for 6 % |
|---|---|---|
| 69.8 B | 1,000 keys a month, long run | at least 1.16 KB |
| 72 B | test 24's asserted bound | at least 1.20 KB |
| 74.9 B | 100 keys a month, 50 years | at least 1.25 KB |
| 85.5 B | 10 keys a month, 50 years | at least 1.43 KB |

The half-outcome 5 % line needs only `b ≥ 0.75 KB` at 74.9 B. So the release notes quote test 24's long-run figure
divided by test 1's **measured** `b`, never 1.3 KB unless the measurement agrees. If the measured all-outcome ratio
is over 6 %, it goes to CM Design.

**Holders that never close (S18; CM Design ruling 3).** A pinned record whose holder never closes is kept for good.
Its carried copy replaces its original at each re-carry, so it adds no repeated cost, but each **new** such record
adds about one archived record's bytes (about `b`) for good. So the pin term is flat only while P is flat. With

- `p`, pinned keys per archived record, and
- `f`, the share of pinned keys whose holder never closes,

the post-horizon growth ratio is about `filter term + f × p`. The filter term is 5.4 % at all outcomes and 2.7 % at
half (1,000 keys a month, long run, with 64 B per object). The acceptance line is unchanged (CM Design ruling 3):

| Outcomes; `p` | `f` = 0 | `f` = 5 % | `f` = 20 % | Line (12-month mean) |
|---|---|---|---|---|
| Half; 0.1 | 2.7 % | 3.2 % | 4.7 % | 5 % |
| Half; 0.3 | 2.7 % | 4.2 % | **8.7 %** | 5 % |
| Half; 1.0 | 2.7 % | **7.7 %** | **22.7 %** (worst month also over 15 %) | 5 % |
| All; 0.1 | 5.4 % | 5.9 % | **7.4 %** | 6 % |
| All; 0.3 | 5.4 % | **6.9 %** | **11.4 %** | 6 % |
| All; 1.0 | 5.4 % | **10.4 %** | **25.4 %** (worst month also over 15 %) | 6 % |

- **The line holds while** `f × p` is under the headroom: at half outcomes `p ≤ 46 %` with `f` = 5 % and
  `p ≤ 11.5 %` with `f` = 20 %; at all outcomes `p ≤ 12 %` and `p ≤ 3 %`.
- **The all-outcome rows are a bound, not a likely case.** Credits and expiries, the all-outcome workload, are pinned
  by nobody; pins come from production and force-supply consumption, which also write demands, reservations, legs
  and consumptions. So heavy pinning comes with the half row or lower.
- **It is retention, not horizon overhead.** These records are still read by live objects, so no horizon may drop
  them. The term stops when the holder plugins' own limits stop P growing (production: 65,536 executions and 16,384
  projects in a root), which can take decades.
- **Test 1** fixes the long project's inputs after month `H` and asserts ΔP = 0, and both arms print ΔP, so CM can
  read its own `f × p` from a measured run.

The other post-horizon term is flat at a constant rate: the window (`(H + interval) × r` records at about `b`).

**Transient per advance.** The advance's steps write (revision 6: in budgeted steps, not in the close):

- the prune's rewritten index pages, in place of revisions 1-5's rebuilt window index: about 0.7 KB written and
  0.85 KB read a pruned entry (review r6's model; revision 6's 0.2 KB was the index's size per entry, not its rewrite
  cost), so about 1.4 MB at test 1's 2,000 leaving records a month and about 21 MB at 30,000;
- the staged filter pages: at 1,000 cut keys into a filter of 10^6, about 1,000 leaves (about 2.3 KB each) and
  about 6,000 interior pages (about 0.2 KB each), about 3.5 MB, plus the upper pages rewritten once more by each
  later build step (a few hundred KB an advance).

That is about 5-6 MB written per monthly advance at test 1's scale, against 1.3 MB of growth. **Stale index entries
are transient only if the prune finishes before the month-end save** (B14): each month of them held in a save is
about 0.22 KB × the leaving records of stored index, about 17 % of a month's pre-horizon growth, which put the first
month after the first cut at 19.2 % and 21.5 % in review r6's model; pruned before the save, 2.3 % and 4.5 %. The
in-force filter pages a build replaced stay until the month's sweep (B13). The batch's F372 drops remove the
superseded pages before any sweep (test 1 asserts this exactly), and the next sweep removes the leaving records. So
this is transient and not growth. Each chunk of an advance writes its carried records host-side, about
`max_records × 1.1 KB` at most: about 1.1 MB at 1,024 (§5).

**Other costs:**

- **An ordinary boundary:** no change to the root, which is constant size (about 600 B).
- **A lookup in the filter:** at most depth + 1 pages. The depth is about log2(N / 44) + 1, so about 16 pages at
  10^6 keys and 19 at 10^7. Through the filter cache (§6), a warm lookup reads no store object below the root and
  costs about 1.5-2.5 µs; the root is read through the store once a boundary.
- **The duplicate checks of a 2,048-item boundary (S19, S20):** about 60-80 ms on the first boundary after a load
  without prefill, falling to under 10 ms after about 15 boundaries at 10^6 keys; about 3-5 ms warm. The prefill at
  load takes about 0.35 s at 10^6 keys (§6). Command admission does one lookup per command, about 2 µs warm.
- **A horizon apply:**
  - every step: index entries for at most `max_records` carried keys and for the pruned keys, through the per-apply
    page memo (§5, not the filter cache); the build's cursor; no source or leaving blob;
  - the close only: handlers, O(Σ holders); pin resolution, at most one window index of page reads (cached) plus P
    lookups in memory;
  - 3 to 4 receipt lookups at the opening commit.
- **A host prepare, per step:** within the budget, the chunk's distinct source blobs, the leaving blobs from the
  build cursor, the staged filter paths they touch, and the index pages the prune touches (S6, S25).
- **A horizon enqueue, on the caller's thread, per step, the close included (S25):** at most `max_write_bytes ×
  28 µs/KB + max_read_bytes × 3.6 µs/KB`, plus one oversized unit if one occurs; **about 90-100 ms at the suggested
  CM budget** (1,024 records, 8 MiB read, 2 MiB write). A monthly advance with its prune is about 4-10 such steps at
  scale A, and fits 30 boundaries up to the stated limit (§5, revision 8).
- **A restore:** O(1): head directory, cut directory, lookup root page, filter root page, and an open advance's staged
  root. CM's strict prefill at restore and load adds O(filter) up to the cap: about 0.35 s at 10^6 keys (§6).
- **The full audit:** offline, O(filter).

## 13. Known limits

- Only campaigns activated with the limit get a horizon (R8).
- The filter grows about 57 B per cut `Outcome` key and about 41 B per `Loss` key. With 64 B per object, its
  long-run 12-month mean is 5.3-5.8 % of pre-horizon growth at all outcomes and 2.7-2.9 % at half, at 100 keys a
  month or more. Below about 20 keys a month the all-outcome mean passes 6 % (§12).
- The all-outcome margin depends on the measured bytes per archived record: 6 % needs at least 1.16-1.25 KB (§12).
- Holders that never close add about `f × p` to the growth ratio until their plugins' limits stop them (§12).
- A filter lookup reads about 16 pages at 10^6 keys; warm, the filter cache serves all but the root, which is read
  through the store once a boundary. Warm stays under 10 ms a 2,048-item boundary while the decoded filter fits the
  cap, about 3.5 million keys at 128 MiB. Every load starts cold: without the prefill, about 15 boundaries at 10^6
  keys and 40 at 3·10^6 run over 10 ms; the prefill takes about 0.35 s and 1 s (estimates), longer on a disk store.
- **Accepted (D26):** the filter cache can let a lookup succeed after a filter page below the root, which this
  attached store served earlier, was lost or corrupted in the store, and a root lost after its scope's read answers
  for the rest of that scope. The strict prefill on a fresh restore finds it up to the cap, the audit beyond it.
  Lookup-index pages are never cached, and roots are never served from the cache.
- A horizon step's enqueue runs on the caller's thread: about 90-100 ms at the suggested budget (estimate, not
  measured; test 26 measures it), more only by one unit larger than what is left: the read of one source blob, such
  as 256 very large records (S26, N24), or an opening step's line search (§24). Without byte limits a
  step does all remaining build and prune work, and scattered carries can take seconds at larger blobs.
- An advance needs at least one boundary per step: about 4-10 a month at scale A, 6-13 at three times CM's measured
  rate. If its steps outnumber the boundaries of an advance interval, the cut lags and the window grows (N18, S25,
  S31).
- **The growth line assumes a horizon advance every month, at a rate within the limit** (revision 8, S38, restated
  after test 26): about 2,700 filter keys a month at half outcomes with carries up to 3.5 times the leaving records,
  about 6,400 with one month's carry, about 9,280 with little carry (measured; §5), with 2 ordinary commits a month
  and daily boundaries. Hosts above it are out of scope; their remedy is more than one step per boundary, not built
  here. A paused month grows at the full pre-horizon rate, and catching up takes two advances (§5). The release notes
  state both. **0.34.0 (H1, H2):** §5 gives the revised fits with read-back charged.
- **The figures hold only for a host that saves after the prune finishes** (CM Design's note on revision 8), and
  assume each cut removes whole months (S37). A host
  that always saves before the pass ends reads about 19-22 % in the first month after the first cut and about
  5.96-6.2 % on the all-outcome 12-month mean; an advance opened mid-month makes the first cut partial (about 51-52 %
  that month).
- **The host must prune before each month-end save** (B14); a save that holds a month of stale entries costs about
  17 % of a month's growth and is still restorable (the audit is stale-aware, B11).
- A root activated with an archive head cannot cut below its first limited revision (S29).
- **The restore check does not find filter damage below the root** (S27); the strict prefill does, up to the cap,
  and the audit beyond it.
- A misspelled owner plugin name in an archive name looks like an absent owner; only the constant and
  `unowned_archive_pin_targets()` catch it.
- **Digest collisions:**
  - a 128-bit key digest gives a false match with chance about 3·10^-31 per lookup at 10^8 keys, and about 10^-23
    over a whole run (the birthday bound, N1);
  - a 64-bit request digest, read only after a key match, adds a 2^-64 chance of reading another request's re-send as
    this one's.
- Payloads behind the horizon are gone.
- **Pin completeness is each holder plugin's contract.** A holder that does not pin a key some plugin reads for its
  object, or admits a holding without the in-state check, loses the record. The reader then gets its "unavailable"
  refusal, or `ArchiveBehindHorizon` at restore.
- A holder that never closes keeps its records, re-archived about once per `H`.
- The window is at most `H` plus one interval, plus the commits of an open advance. A host that cuts less far keeps
  more.
- A horizon step carries at most `max_records` ≤ 16,384 records, and reads and writes at most its byte limits when
  set. A larger advance takes several steps, during which the cut waits.
- Step A's limits stay:
  - only the latest save lineage restores;
  - no fork is kept across a sweep;
  - the host holds the sweep exclusion and passes its store handles;
  - without the floor, a walker cannot tell a sweep from store damage.
- The full filter audit is offline only.

## 14. Alternatives considered

- **For B4, a carry-only horizon commit** (r2 option b). It would bound pinned records per revision, but it needs a
  new count rule and still caps an advance at one room. CM Design required the chunked carry.
- **For B4, a cut finer than a commit** (r2 option a). The cut point would become `(revision, blob)`. Every walker,
  the floor and the restore check would need a second coordinate. The chunked carry changes none of them.
- **For B5, a B+-tree over the key digest.** About 69 % fill, depth 3-4, no waves. It needs separator keys and
  interior splits, which is more than the trie's rule, so CM Design's condition excludes it.
- **For B5, a 4-way split.** Simulated worst 12-month mean 61 B (67 B), worst month 78 B (93 B): better than 16-way,
  worse than binary, with no saving in complexity.
- **For B5, packed leaves** (entries concatenated without quotes, cap 80). It saves about 3 B a key (worst 12-month
  mean 60 B, 66 B with overhead) but changes the leaf encoding that review r2 accepted. Not taken.
- **Keep pinned records in place by marking their blobs (B2), instead of carrying them.** Rejected on bytes (N8):
  - a pin keeps its whole blob: up to 256 records, about 280 KB with 4,096-record commits, or about 30 KB with
    commits of 27;
  - pins are spread over time, since inputs are consumed month by month, so P pins keep about P blobs. A thousand
    long-held pins would keep 30-280 MB instead of about 1.3 MB carried;
  - and the cut would sweep the directories that authenticate those blobs, so a kept blob could no longer be tied to
    its commit.
- **A revisable `max_pins`.** Not needed: charging only the carry is sound (§4), and the chunked carry removes the
  last bound.
- **Step A's root stamp map** for resource. The live root is rewritten every resource boundary, so resource uses
  dated receipts instead (D13).
- **A kernel phase barrier for pins.** The lag is cheaper and changes no scheduling.
- **Directory pins for witnesses.** They would need a production format change. Witnesses are checked by count behind
  the cut instead, with exact inputs (D4, N3).
- **A key-only filter** (R4).
- **JSON-object filter entries** (r1 B3). They are 73 B, and a full leaf overflows its page.
- **A resource host-pin command** (D1).
- **Refusing a participant without an owner** (revision 2). It broke production-only runs (B6). Revision 4 refuses
  only a participant whose named owner plugin is active and does not own the archive (S17).
- **Resolving the close in the index the commit leaves** (revision 3). It cannot see an uncarried pin (B7).
- **A horizon enqueue form that calls `archive_pins` itself** (S15). A second enqueue entry point, while the in-state
  close already catches a wrong pin set.
- **A process-wide page cache of lookup and filter pages** (revision 4, S19). It changed the 0.30.0 lookup contract
  on every run and made a boundary's success depend on other runs' reads (review r4, B9).
- **Caching lookup-index pages too, per store** (B9). It would change `gap_g52`'s read counts and failures for runs
  without the opt-in, for no gain against the 10 ms line, which is about the filter.
- **Stating the close's figure instead of bounding it** (S25). CM Design ruled it must be bounded.
- **Rebuilding the window index in staged steps** (S25). The live index keeps changing under ordinary commits while an
  advance is open, so a staged copy would have to replay them; treating entries below the cut as absent and pruning
  later needs no copy and changes no answer.
- **Closing with an empty final chunk in its own commit** (r5's optional fix). It halves the close but still leaves
  O(window + cut keys) in one enqueue; the staged build bounds it.
- **A chunk limit in bytes only** (S21). It bounds reads but not writes: a dense carry of 16,384 records reads few
  bytes and writes about 18 MB.
- **Pin-key order for chunks** (revision 4). Every chunk re-read nearly every source blob `R` touches (S21).
- **A page cache scoped to one boundary** (S19). It is cold at every boundary start and shares only the top 11 levels
  of a 2,048-item boundary, about 6-9 uncached pages a lookup, so it cannot reach CM Design's 10 ms.
- **A cache of raw page bytes in the host's store.** Each hit would still pay the id check and the decode, about 15 µs
  a lookup, about 30 ms a 2,048-item boundary.

## 15. Acceptance mapping

| Row text | Where | Tests |
|---|---|---|
| a resource format change dating each page by sim time | §3 | 9, 10, 21 |
| chains from before activation aging from activation | §3 | 9 |
| a back-reference hook through which a plugin (CM's included) declares … | §4, hand-back Hook API | 7, 14, 15, 19, 20 |
| a horizon commit that leaves one out being refused | §4, §5 step 4 | 6, 7, 17, 18, 22, 23 |
| filter keeping request digest and applied flag for Outcome and Loss only | §6 | 2-4, 16, 24 |
| sibling-rejected lease start and same-request resend behave as before | §6 | 3, 4 |
| growth: 12-month mean ≤ 5 % at half outcomes and ≤ 6 % at all outcomes, with 64 B per object; no month over 15 % (CM Design's line) | §12 | 1, 24 |
| a duplicate behind the horizon is refused | §6 | 2 |
| a restore after a sweep equals one before it | §7, §8, §9 | 5, 14, 18 |

## 16. Decisions for CM Design

D1-D13 stand as revision 2 left them, with the changes below. D14 is withdrawn.

- **D1.** Host references go through a host plugin. There is no resource host-pin command.
- **D2 (changed).** The one-commit lag, with a host-chosen cut at or before the previous line. The cut takes effect
  when the advance closes.
- **D3.** `archive_pins` is on `Canwu` and `CompactedCanwu`, not on `CanwuRun`.
- **D4.** Witnesses are checked by count behind the cut, with exact inputs.
- **D5 (restated).** There is no pin budget. Only the carry is charged, in chunks of one room each (§5).
- **D6.** Request digests are 64-bit and key digests 128-bit.
- **D7.** Extra carried keys are allowed.
- **D8.** The line governs only admission. Lookups answer `Found` up to the cut.
- **D9.** Withdrawn in revision 2.
- **D10.** The first advance cuts nothing (revision 8: the "nothing" cut is revision 1, D38).
- **D11 (extended).** F372 also drops filter pages, and, under step A's F4 (a), the lookup and filter pages of stale
  and abandoned batches.
- **D12 (ruled by CM Design).** Traces live in CM's own records, so no pins are needed.
- **D13.** Resource dates commits in receipts, not in step A's root stamp map.
- **D14 (withdrawn).** The input-leg fix is `e-prd-leg`'s (§8).
- **D15 (new; CM Design's B4 ruling).** The carry is written in chunks across commits, and the cut moves when the
  last chunk applies. Ordinary commits may apply while an advance is open. Only the closing commit collects pins and
  can be refused for a missing one.
- **D16 (new, B6).** A participant whose archive has no active owner is accepted and never called.
- **D17 (new; CM Design's B5 ruling).** The filter is a binary trie. The acceptance is the 12-month mean, with the
  worst single month stated (§12).
- **D18 (new, S8; revision 5).** The resource floor key is `RESOURCE_ARCHIVE_FLOOR_KEY` = `"canwu-resource/archive"`,
  its own literal, not defined through the pin archive's constant, and never renamed after G-140 ships (CM Design
  ruling 1 of 2026-12-11; CM records it). Revision 3's `"canwu.resource.archive"` was renamed in revision 4 and
  never shipped. The base is the cut revision or 1, and the sweep's floor is the lower of the save's and the live
  run's (step A C3).
- **D19 (new, N7).** The host participant read answers `ArchiveBehindHorizon` for a participant that left the
  window, not `None`.
- **D20 (new, N6).** Inside a boundary, the lookups' `ArchiveBehindHorizon` is mapped to `InvalidArchive` and fails
  the boundary, as every store error does today.
- **D21 (revision 4, B7).** The close checks pins against the pre-commit index: `PinNotCarried` exactly when a pinned
  key's pre-commit entry is behind the target cut and the chunk does not carry it.
- **D22 (revision 4, S16; revision 5, S21; revision 6, S25, S26; CM Design rulings 2, 4 and revision 6's ruling
  2).** Every horizon commit is a step under one host budget, `ResourceArchiveStepBudgetV1 { max_records:
  1..=16,384 (default 16,384), max_read_bytes, max_write_bytes: None | ≥ 1 MiB (default None) }`. Chunks take `R` in
  source order, a source blob's keys all or none except at `max_records` or (revision 7, N24) the write limit;
  `selected` fills last (S30). The enqueue runs on the caller's thread. **Any step, the close
  included, takes at most about 90-100 ms at the suggested CM budget (1,024 records, 8 MiB read, 2 MiB write)**,
  plus one unit larger than the budget if one occurs (estimate; test 26 measures it).
- **D23 (revision 4, S17; revision 5, S22).** Archive names are `<owner plugin>/<suffix>`, the suffix without `/`,
  so the owner is everything before the last `/`; owners must name `"{plugin}/…"`. Resource's is
  `"canwu-resource/archive"` (`RESOURCE_ARCHIVE_PIN_ARCHIVE`). A participant whose owner is registered but does not
  own the archive is refused; one whose owner is absent is inert. Every rule is a pairwise check in the
  `register_plugin` call of the pair's later member, in either order and on rehydration. New host read
  `unowned_archive_pin_targets()`; `archive_pins` on an unowned archive is `InvalidInput`.
- **D24 (revision 4, S19; revision 5, B9; CM Design ruling 1).** A cache of decoded **filter pages only**, one per
  attachment (`Arc<ArchiveAttachment { provider, cache }>`, revision 6), shared by forks; cap per attachment, default
  128 MiB. The filter root is read through the store once per scope, held in that scope's own slot (S24); the head
  directory as today. Host lookups that take a store bypass it (S28). A run without the opt-in never touches
  it, so `gap_g52` is unchanged. Estimated at 10^6 keys: about 60-80 ms on the first boundary after a load without
  prefill, 3-5 ms warm; warm under 10 ms up to about 3.5 million filter keys at the default cap. Test 25 measures
  it; a warm figure over 10 ms goes to CM Design.
- **D25 (revision 4, B8; revision 5, S23; CM Design ruling 3).** Test 1 asserts CM Design's line in two arms plus a
  long-run extrapolation from its own measured filter bytes per key, scaled by the crate filter code's long-run to
  early ratio, and the measured bytes per record. The release notes quote that figure, and §12's never-closing table
  (`f` = 5 % and 20 %) beside the unchanged line.
- **D26 (revision 5, B9; CM Design ruling 2 of 2026-12-11).** **Accepted:** a filter page below the root that the
  attached store served earlier and has since lost or corrupted is answered from the cache, so that boundary applies
  where a fresh process would fail it. Intact stores, missing roots, unattached stores and runs without the opt-in
  behave exactly as without the cache. A root lost after its scope's read answers for the rest of that scope (S24).
  The crate docs state the case. The restore check does not find it (S27); the strict prefill does, up to the cap,
  and CM runs it inside the fresh restore before keeping a save and at load (CM Design ruling 1 of revision 6).
- **D27 (revision 5, S20; revision 6, S27, N19; CM Design ruling 3, and ruling 1 of revision 6).** A host prefill
  call at load, `prefill_resource_archive_filter_cache`, **strict** (a missing or forged page is `InvalidArchive`),
  breadth-first, stopping at the cache's cap (complete below the cap, `complete: false` above it); writes no state
  and changes no digest.
  Estimated about 0.35 s at 10^6 filter keys on an in-memory store, about 1 s at 3·10^6; a disk store at 20 µs a
  read would take about 1.2 s at 10^6, over the 1 s target. Test 25 measures it; over 1 s at 10^6 goes to CM Design.
- **D28 (revision 5, S22).** Archive pin names are checked pairwise at `register_plugin`, never at an execution call;
  suffixes carry no `/`. Taken in place of review r4's "every registered `q` whose `"{q}/"` prefixes the name",
  which is order-dependent when plugins `a` and `a/b` are both registered.
- **D29 (revision 6, S25; CM Design ruling 2 of revision 6).** The close is bounded by building the new filter in
  budgeted steps into a staged root that no lookup reads, and switching the cut and the filter root together in one
  O(1) closing step. The window index is no longer rebuilt: a lookup treats an entry below the cut as absent, and
  stale entries are pruned in later steps (revision 7: a budgeted prune pass, D35). Atomic for replay: only the
  closing step changes a lookup answer.
- **D30 (revision 6, S28).** The kernel cache is generic (`Any` values with reported sizes); its contract
  (immutable, content-addressed, authenticated, "answers for a store that lost it") is rustdoc, not enforced.
  Resource caches filter pages only. No cached host lookup form is added.
- **D31 (revision 6, N20).** Under `continuation-gate`, the shadow gets its own attachment and cache; filter-count
  assertions run on `CompactedCanwu`; the accepted case panics a gated run, which is right for a test tool.
- **D32 (revision 7, B11).** The prune deletes canonically (a page over 8 keys or fewer collapses into a leaf), and
  resource's restore audit under the limit is stale-aware: window entries must match the window, below-cut entries
  are collected, and the canonical rebuild of both must equal the stored root.
- **D33 (revision 7, B12).** The scope slot is keyed by root id; a lookup takes the root id from the state it reads,
  so a lookup after a close in the same boundary walks the new root. Two root reads in such a boundary.
- **D34 (revision 7, B13).** In-force filter pages a build step replaces are listed nowhere and left to the sweep;
  `superseded_filter_pages` names only earlier staged pages. Test 1's exact store check holds after each sweep.
- **D35 (revision 7, B14; CM Design's note).** A prune pass with a cursor in the root, budgeted in every horizon
  step, with prune-only steps when no advance is open; at most 16,384 keys a commit. **The host prunes after each
  close, before the next month-end save**; test 1 asserts it and the first month after the first cut against 15 %.
- **D36 (revision 7, S29, S30, S31, N24).** No first-commit index rebuild: entries without `r` read as before
  `first_limited_revision`, and a cut must not fall below it on such a root. `selected` fills last. The build
  inserts every leaving `Outcome` and `Loss` key. A chunk splits a blob's keys at the write limit.
- **D37 (revision 7, pause).** The growth line assumes a monthly advance; a pause's catch-up takes two advances; the
  release notes state it (CM Design's note: stating it is enough).
- **D38 (revision 8, B15).** An entry without `r` reads as revision `F − 1` (`F` = `first_limited_revision`)
  everywhere: `R`, source order, the pin check, lookups, the prune, `PrunedNotStale` and the audit. The "nothing"
  cut is revision 1. A close that does not move the cut opens no prune pass.
- **D39 (revision 8, S33, N28).** Apply step 2 refuses `open` while an advance is open and `carried`, `build` or
  `closes` while none is; a horizon commit with neither an advance nor a pass open is `PruneMisplaced`; a prune-only
  step applies. `ResourceArchivePruneWalkV1` gains `from` (must equal the cursor); pruned keys lie in `(from, to]`
  and the enqueue checks every stale entry there is removed.
- **D40 (revision 8, S34).** `resource_archive_horizon(run)` is the host's cheap read of the live root (targeted
  read, not `resource_state`); `resource_archive_filter_root(run)` stays as its sibling. The prepare returns
  `Ok(None)` when nothing is due. Smallest surface: one read function, one `Option` on the prepare's result.
- **D41 (revision 8, S36).** The audit refuses a below-cut entry at or before the open pass's cursor, and any
  below-cut entry with no pass open; with no pass open it is exactly 0.30.0's audit.
- **D42 (revision 8, S35, S37).** Test 30's cross-run oracle stops at the first cutting advance and compares
  answers and the filter, not lookup roots; canonical deletion is checked in-run by the exact audit. The growth
  figures carry two conditions (pass done before the save; whole-month cuts), "after" starts at the first save
  after a moved cut, and the always-late host is stated at about 6 %.
- **D43 (revision 8, S38; CM Design's throughput ruling).** The design states a limit (about 3,000 filter keys a month
  at half outcomes with carries up to 3.5 times the leaving records; about 6,400 with one month's carry; about 11,600
  with little carry; formula in §5), in this proposal and the release notes beside the monthly-advance assumption.
  After test 26 the stated figures are the ones measured to fit (CM Design, 2026-12-17): about 2,700, 6,400 and 9,280
  at half outcomes, and 4,635, 9,000 and 11,970 at all outcomes (0.34.0, with the read-back charged:
  2,100, 5,760 and 9,280 at half outcomes, or 3,605, 8,100 and 11,970 at all outcomes). Hosts above it are out of scope; their remedy, more
  than one step per boundary, is named, not built. Scale B is withdrawn; test 26 reports horizon steps a month (CM's
  STOP counts steps, above 14 trips) at scale A and at the limit, and the formula stays in §5 (CM Design's note on
  revision 8).
- **D44 (revision 8, CM Design's note).** The growth line (15 % worst month, 5 % / 6 % means) holds only for a host
  that saves after the prune finishes, stated in §12 and §13. CM's month-end autosave runs the remaining prune
  steps first, using `resource_archive_horizon(run)` (accepted).

## 17. Review r1: disposition

| Finding | Taken? | Where |
|---|---|---|
| B1 pin lists; economy row unimplementable | Taken. Per-plugin lists from own records; force-supply pins externality intents and participants; production pins every execution and project in any state, legs and outputs included; the pin rule added; 10 reads walked. | §4 |
| B2 budget stall; "older line" remedy | Taken. Host-chosen cut in `(C_{k-1}, L_{k-1}]`, monotone, default `L_{k-1}`. No pin budget: only the carry is charged. Revision 3 writes the carry in chunks (r2 B4). Blob-marking alternative evaluated and rejected. | §3, §4, §5, §14 |
| B3 filter leaf overflow; 55 B wrong | Taken. Fixed-length entries (49 and 33 characters); a full leaf about 3.5 KB; growth defined. Revision 3 restates the bytes per key for the binary trie (r2 B5). | §6, §12 |
| S1 admission in state | Taken. `resource_archive_pin_admissible_in_view`; the host form is advisory; witness creation needs no check. | §4 |
| S2 input leg hot-only | Taken, then handed to `e-prd-leg` (r2 S9). | §8 |
| S3.1 enum name and `Absent` | Taken. Step A's `ArchivedRecordV1<T, B>` with `ResourceArchiveBehindHorizonV1 { Filtered, NotInWindow }`; `Absent` only when exact. | §6 |
| S3.2 admission site | Taken. Its own row. | §6 |
| S3.3 older save | Taken. Step A's floor rule; the restore check; call sites named. Revision 3 corrects the default and the floor runs (r2 S8). | §7 |
| S3.4 F372 | Taken. Step A F4 (a), extended to filter pages; test 12 with stale and abandoned batches. | §7 |
| S3.5 sweep | Taken. Step A's exclusion, stuck handles, `ArchiveSweepHandle`, floor call. | §7 |
| S3.6 self-line | Taken. The line is capped at the prior head. | §3 |
| S3.7 test 11 | Taken. A unit test. | §11 |
| S4 receipts by revision; missing `r` | Taken. Sequences named in the extension and line; receipts carry `revision`; which commit archives which receipt stated; `r` rule. | §3, §5 |
| S5 change surface | Taken. Revision 3 adds production-only runs and the benchmark harness (r2 B6, N7). | §2 |
| S6 growth, transient, restore cost | Taken. Revision 3 corrects the transient assertion (r2 S11). | §7, §12 |
| S7 tests | Taken. Revision 3 fixes the rest (r2 S13). | §11 |
| N1 collision bound | Taken. | §13 |
| N2 hot buckets in reads | Taken. | §4 |
| N3 witness authentication | Taken. | §8 |

## 18. Review r2: disposition

| Finding | Taken? | Where |
|---|---|---|
| **B4** one revision can exceed the carry room, so a horizon stalls | Taken, as CM Design required: the carry is written in chunks of at most 16,384 records across commits, and the cut moves only when the last chunk applies. Any legal cut, the smallest included, closes after at most `⌈|R| / 16,384⌉` commits; the proof is by induction over commits (`R` never gains a key; each chunk removes its keys; the close checks the invariant). Each commit's work is bounded by one room: about 18 MB written, no source blob read. `CarryExceedsCommit` is removed. Test 17 builds a revision holding 16,469 pinned records and cuts past it at the smallest cut. | §5, §11 (17), §16 (D15) |
| **B5** the 16-way trie splits in waves; worst month about 11 % | Taken. The filter is a binary trie (a full leaf splits in two by the next bit), which is the same rule with a fan-out of 2. Simulated worst 12-month mean 64 B a key (71 B with 64 B per object), worst month 68 B (78 B) at 300 keys a month or more and 79 B (96 B) at 100. At all outcomes: 12-month mean 4.9 % (5.5 %), worst month 6.1 % (7.4 %). At half: 2.5 % (2.7 %) and 3.0 % (3.7 %). The worst month stays under CM Design's 15 % line everywhere; the 16-way trie reached 15.9 %. The acceptance is CM Design's 12-month mean; test 1 asserts it and prints the worst month; test 24 fails a waving rule. | §6, §12, §11 (1, 24), §16 (D17) |
| **B6** production-only runs refused at activation | Taken. A participant whose archive has no active owner is accepted and never called. Two owners are still refused. Test 15 activates and restores production alone. | §2, §4, §11 (15), §16 (D16) |
| **S8** restore-check default, floor key, floor run | Taken. The base defaults to 1. The floor key is `resource_archive_floor_key()` = `"canwu.resource.archive"` (renamed `canwu-resource/archive` in revision 4; never shipped; its own literal from revision 5, N13). The sweep's floor is the lower of the save's and the live run's (step A C3). The check also loads the head's lookup root page (step A C2). Test 5 covers the latest save before and after the sweep, a newer live horizon, an earlier autosave and a save that never cut. | §7, §11 (5), §16 (D18) |
| **S9** §8 re-implements `e-prd-leg` | Taken. §8, the §2 row, D14, §15 and §17 now build on `e-prd-leg`. G-140 maps the fallback's answers, pins the leg, and routes witness creation through the same helper. Test 18 is now the horizon case. The production hash note is added. | §2, §8, §11 (18), §16 |
| **S10** the pin rule cannot be followed for a cross-plugin read | Taken, in the reviewer's words: the plugin whose root holds the live object pins every key that any plugin's system, command or restore check reads for it, and a cross-plugin reader says so in both plugins' docs. | §4 |
| **S11** test 1's transient assertion fails by design | Taken. Test 1 now asserts that after each horizon batch's F372 drops, the lookup and filter page namespaces equal the manifest's marks exactly. | §11 (1), §12 |
| **S12** test 10 cannot pass: format number in the root | Taken. Test 10 compares store objects and manifest marks byte for byte, and the root re-encoded at format 9. | §11 (10) |
| **S13** tests that cannot reach their cases or cannot fail | Taken. Test 6 keeps `PinNotCarried` and `PinsUnavailable`, reached through public paths; the forged cases move to the new unit test 23. Tests 14, 19 and 20 assert their keys were carried. Test 5 adds the latest save (S8). Test 17 is redone for B4. | §11 |
| **N4** test 16's prefix | Taken. In the binary trie the deepest full leaf is at a 122-bit prefix. | §6, §11 (16) |
| **N5** receipts | Taken. Line and cut checks need `Committed` receipts; a table states which receipt carries which fields; a line at revision 1 needs no receipt of revision 0; `dated_from` against the row's "from activation" is explained. | §3, §5, §11 (23) |
| **N6** error codes | Taken. Inside a boundary the callers keep mapping to `InvalidArchive` (the boundary fails); `fails_boundary` is unchanged. The audit's `r` rule is resource-only. | §3, §7, §16 (D20) |
| **N7** change surface | Taken. The benchmark harness, the host participant read (`NotInWindow` gives `ArchiveBehindHorizon`), and witness creation in row 6. | §2, §4, §16 (D19) |
| **N8** apply cost and the blob-marking argument | Taken. The apply checks carried keys by index entry only, and the enqueue check vouches for the copies. The blob-marking rejection now rests on bytes and on swept directories breaking blob authentication. | §5, §12, §14 |
| Test 2 (table note) | Taken. The settlement case is reached through adapter ingress. | §11 (2) |
| Test 9 (table note) | Taken. Only a forged `archive_horizon` is refused at activation (step A's Decision 3). | §11 (9) |
| Test 22 (table note) | Taken. It uses a test plugin and a command due after two horizon commits. | §11 (22) |

## 19. Review r3: disposition

| Finding | Taken? | Where |
|---|---|---|
| **B7** the close resolves pins in the rebuilt index, so `PinNotCarried` never fires | Taken as the reviewer proposed. The close looks each pin up in the pre-commit index, the same index and page cache the chunk check reads. `PinNotCarried` fires exactly when the key's pre-commit entry has `r < C_k` and the chunk does not carry it. Hot, selected, already-carried and unindexed pins pass; only unindexed, non-hot pins are counted as dangling. The proof's step 4 and invariant step are restated. Test 23 adds the unit case, and test 6 reaches it through a phase-6 system. | §5, §11 (6, 23), §16 (D21) |
| **B8** test 1 cannot assert CM Design's line | Taken. Two arms: half outcomes (measured share in `[0.4, 0.6]`, limit 5 %) and credits and expiries only (limit 6 %). Both count 64 B per object, fail on any month over 15 %, print `b`, and assert a long-run extrapolation built on test 24's 72 B bound, since 36 months reach only about 30,000 filter keys. Test 24 now runs 400,000 keys in batches of 1,000 (12-batch mean ≤ 72 B) and 60,000 in batches of 100 (≤ 77 B), with the overhead. The release notes divide by the measured `b`; an all-outcome figure over 6 % goes to CM Design. | §11 (1, 24), §12, §16 (D25) |
| **S14** test 17's cut is illegal; its second chunk is not key-ordered | Taken. The test advances until the first advance `j` whose previous line is past `h`, and cuts at `h + 1`, which is legal because `C_{j−1} ≤ h < h + 1 ≤ L_{j−1}`. It measures `|R|`, asserts chunk 1 is the first 16,384 keys of `R` in pin-key order and chunk 2 the rest. Added: a pin released and taken again (refused), a new pin on a carried record (admitted), and a save, sweep and restore between the chunks, with the advance finished on the restored run; a second run at `m` = 2,048. | §11 (17) |
| **S15** the enqueue check has no pins | Taken. §5 lists what the enqueue recomputes (line, cut, sortedness, `r < C_k` per carried key, copies equal to their sources, the closing index and filter) and what it cannot (the chunk's place in `R`, `R`'s completeness, `closes`). Those are checked only in state, by B7's close. A pin-reading enqueue form was considered and not taken. | §5, §14 |
| **S16** fixed chunk size; host-side cost unstated | Taken, with CM Design's ruling 2. The host passes `m`, `1 ≤ m ≤ 16,384`, default 16,384; the proof's bound becomes `⌈|R| / m⌉`. The enqueue runs on the caller's thread, holding the run: about 65-90 ms at `m` = 2,048, up to about 150 ms when every carried record has its own source blob (estimates scaled from VOL). Per-chunk bytes written and read, and the in-boundary payload (0.15-0.3 MB at 2,048), are stated. Test 26 measures it in the code phase. | §5, §11 (26), §12, §16 (D22) |
| **S17** "never called" decided at the wrong time; typos silent | Taken. Archive names are `<owner plugin>/<suffix>`: resource's is `"canwu-resource/archive"`, exported as `RESOURCE_ARCHIVE_PIN_ARCHIVE`, also the floor key (from revision 5 the floor key is its own literal of the same value, N13). A participant whose named owner plugin is active but does not own the archive is refused, which catches a misspelled suffix; one whose owner plugin is absent is inert. The rules run when registration closes, whatever the order. `unowned_archive_pin_targets()` lists inert targets for CM's integration test, and `archive_pins` on an unowned archive is `InvalidInput`. Test 15 covers both orders and the refusals. | §4, §7, §11 (15), §16 (D18, D23) |
| **S18** never-closing holders | Taken, with CM Design's ruling 3. §12 adds the term `f × p` and a table at `f` = 5 % and 20 % for `p` = 0.1, 0.3 and 1.0, beside the unchanged line, with the headroom for each. Test 1 fixes the long project's inputs after month `H`, asserts ΔP = 0 and prints ΔP. | §11 (1), §12 |
| **S19** about 17-20 store reads per fresh duplicate check | Taken, with CM Design's ruling 1 (cache required, at most 10 ms warm for a 2,048-item boundary). A process-wide cache of decoded lookup and filter pages, filled on read and by the host's own writes, capped by the host (default 128 MiB). Estimated about 80 ms cold and 2-4 ms warm at 10^6 keys; warm under 10 ms up to about 3 million filter keys at the default cap, about 15 ms at 10^7 unless the cap is raised. A boundary-scoped cache cannot reach the line. Test 25 measures cold and warm in the code phase. | §6, §11 (25), §12, §14, §16 (D24) |
| **N9** test 24 passes a 4-way rule | Taken. Test 24 asserts the split shape directly, which fails every fan-out above 2. | §11 (24) |
| **N10** rate-dependent figures | Taken. The tables carry rate and run length, the 15 % claim reads about 20 %, and the failure below about 20 keys a month is stated. | §6, §12, §13 |
| **N11** where carried blobs go | Taken. Their own list, `carried.blobs`, with the same 64-blob bound. | §5 |
| **N12** small spec gaps | Taken. `archive_pins` on an unowned archive is `InvalidInput`; key order is pin-key order; a dropped pin may come back only after a new admitted holding. | §4, §5 |
| The baseline (integrator) | Taken. §12 states the `b` each worst-mean figure needs for 6 % (1.16-1.25 KB at 100 keys a month or more; 1.43 KB at 10), withdraws revision 3's "upper bounds" claim, and says the release notes use the measured `b`. | §12 |

## 20. Review r4: disposition

| Finding | Taken? | Where |
|---|---|---|
| **B9** process-wide cache changes the 0.30.0 lookup contract and leaks across runs | Taken as the reviewer proposed. Filter pages only; one `ArchiveObjectCache` per attached store, created with `set_plugin_archive_object_provider`, shared by forks, cold on every new store; cap set on the run (`set_archive_object_cache_bytes`, default 128 MiB), no global setter. The head directory and filter root are read through the store once per boundary (a scope counter on the cache), so an unattached store or a missing or forged root fails as today. Runs without the opt-in never touch it; `gap_g52` is unchanged (test 28). Decoded pages find children by id through the cache map, so eviction frees memory (N17). The remaining case, damage below a cached root, is accepted by CM Design (ruling 2 of 2026-12-11) and stated. Test 27 covers the no-store, missing-root, forged-root, fork and accepted cases. | §2, §6, §11 (27, 28), §13, §14, §16 (D24, D26) |
| **S20** "cold" lasts tens of boundaries | Taken, with CM Design's ruling 3. `prefill_resource_archive_filter_cache` at load, breadth-first, bounded by the cap, writes no state, changes no digest; also incremental after a close. About 0.35 s at 10^6 keys and 1 s at 3·10^6 on an in-memory store; a disk store at 20 µs a read would take about 1.2 s at 10^6, over the target. Review r4's warm-up curve is in §6's table. Test 25 measures the sequence after a restore with and without the prefill, and the prefill itself. | §6, §11 (25), §12, §13, §16 (D27) |
| **S21** worst case understated; pin-key order re-reads source blobs | Taken, with CM Design's ruling 4. Chunks take `R` in source order (`r`, `blob_id`, `ordinal`). The limit is in both units, `ResourceArchiveCarryLimitV1 { max_records, max_source_bytes }`: records bound the write and the state room, bytes bound the reads. Worst case restated: records only, about 290 ms (30 KB blobs) and 2.1 s (280 KB) at 2,048; with 1,024 records and 16 MiB, about 90-100 ms whatever the blob size. The stall proof's bound gains a byte term, `⌈2·S / max_source_bytes⌉`, with the byte limit at least 2 MiB. Test 17 asserts source order; test 26 adds scattered carries and the byte limit. | §4, §5, §11 (17, 26), §12, §13, §14, §16 (D22) |
| **S22** no "registration closes" moment; `<plugin>/` loose | Taken. Every rule is a pairwise check inside the `register_plugin` call of the pair's later member, either order, and on rehydration. Owner names start with `"{plugin}/"` and suffixes carry no `/`, so the owner is everything before the last `/`. That replaces the reviewer's "every `q` whose `"{q}/"` prefixes it", which refuses wrongly when plugins `a` and `a/b` are both registered and `a` registers first (D28). `unowned_archive_pin_targets()` is computed when called. Test 15 adds plugin `canwu` owning `canwu-resource/archive`, and the `a` / `a/b` case. | §2, §4, §11 (15), §16 (D23, D28) |
| **S23** test 1's extrapolation rests on a constant | Taken, both forms: test 1 extrapolates its own measured filter bytes per key, scaled by the crate filter code's long-run to early ratio, and asserts its measured bytes are at most 1.03 times that code's figure at the same key count. Test 24 is stated to run the crate's own filter code. | §11 (1, 24), §16 (D25) |
| Check (b), the floor key | Taken, with CM Design's ruling 1. `RESOURCE_ARCHIVE_FLOOR_KEY` = `"canwu-resource/archive"`, its own literal, not defined through the pin constant, never renamed after G-140 ships; the reason (an unversioned floor record reads a renamed key as base 1) is stated. No resource floor key ships in 0.31.0. Test 29 pins the literal. | §7, §11 (29), §16 (D18) |
| **N13** stale key text | Taken. §18's S8 row and §19's S17 row are annotated; the hand-back's D18 and API lines follow. | §18, §19, hand-back |
| **N14** test 24's shape check | Taken. Checked per batch; the rule is "interior iff more than 64 keys share its prefix", which fails the double split. | §11 (24) |
| **N15** ΔP | Taken. ΔP is the month-over-month change in archived pinned keys, in the window and carried. | §11 (1) |
| **N16** test 6's receipt | Taken. `dangling_pins` 0 is asserted on the re-prepared close's `Committed` receipt. | §11 (6) |
| **N17** cache links; two caches | Taken. Children are found by id through the cache map, not linked; §5's per-apply page memo is a separate, per-apply memo of lookup pages. | §6 |
| **N18** chunk throughput | Taken. One archive commit per boundary; the condition (chunks per advance at most the boundaries per interval, less ordinary commits) and the figures at 1,024 records are stated; CM's bench reports chunks per advance. | §5, §13 |
| Typo "a month a month"; `e-prd-leg` line ref | Fixed; §8 cites PRD `query.rs:541-577`. | §6, §8 |

## 21. Review r5: disposition

| Finding | Taken? | Where |
|---|---|---|
| **B10** test 27 cannot catch a cached root | Taken as the reviewer proposed. Root removed, forged and restored on warm run A and on fork F, each expecting exactly one filter-page load (the root) and none below; the fork's "no new reads" assertion withdrawn; two forks on two threads; B's cases kept as the cross-run guard; the no-store case labelled a regression guard that fails at the directory. | §11 (27) |
| **S24** scope state on a shared cache | Taken. A per-scope `ArchiveScopeSlot`, owned by each boundary, host admission call and detached view, passed through the view; it holds the decoded root for that scope. Nothing scope-related on the cache. D26 states that a root lost after its scope's read answers for that scope. | §6, §16 (D24, D26) |
| **S25** closing commit about 0.2 s, more after a pause | Taken, with CM Design's ruling 2 (bound it). Every horizon commit is a step under `ResourceArchiveStepBudgetV1` (records, read bytes, write bytes). The filter extension is built in steps into a staged root (cursor and staged root in the advance); the window index is not rebuilt: a lookup treats an entry below the cut as absent, and prune steps remove stale entries; the closing step is O(1) and switches the cut and the filter root together, so the cut is atomic for replay. Any step about 90-100 ms at the suggested budget; a monthly advance about 6-9 steps, about 40-55 after a six-month pause. New refusals `BuildMisplaced`, `BuildIncomplete`, `PrunedNotStale`. Test 26 measures whole advances; test 30 asserts no answer changes before the close. | §5, §7, §11 (26, 30), §12, §13, §16 (D22, D29) |
| **S26** sizes no code bounds | Taken. A chunk takes every key of `R` in a source blob or none (split only by `max_records`), so an over-limit blob is read once. The stall bound counts units larger than a quarter of the budget instead of assuming a blob size. Written bytes are bounded by the write limit, whatever the record size; the oversized-unit term is stated. | §5, §11 (17) |
| **S27** the accepted case is not caught | Taken, with CM Design's ruling 1. The prefill returns `InvalidArchive` on a missing or forged page and caches nothing below it; the restore check is stated not to find damage below the root; CM runs the strict prefill in the fresh restore and at load; the audit covers beyond the cap. | §6, §7, §13, §16 (D26, D27), §11 (27) |
| **S28** kernel side unspecified | Taken as the reviewer proposed. `Arc<ArchiveAttachment { provider, cache }>`, replaced together by `set_plugin_archive_object_provider`, forks and the gate's two paths; `SimulationView::archive_object_cache`, `archive_scope_slot`; `get`/`insert` keyed by `(namespace, id)` over `Any` with reported bytes; the rustdoc contract; host lookups with an explicit store bypass the cache; the cap per attachment, shared by forks. | §2, §6, §16 (D30) |
| **N19** prefill order and bound | Taken. Breadth-first, stops at the cap: complete below it, `complete: false` above, deeper pages unchecked (the audit covers them). The four-thread subtree prefill is noted only. | §6 |
| **N20** the continuation gate | Taken. The shadow gets its own attachment; filter-count assertions on `CompactedCanwu`; the gate doc updated; `set_archive_object_cache_bytes` needs neither `gated!` nor `drop_shadow`. | §6, §16 (D31) |
| **N21** test 29 a constant check | Taken. Test 29 deserializes a hand-written floor record and shows a save cut below its base is refused. | §11 (29) |
| **N22** stale or loose text | Taken. The hand-back's chunk-order line; "the head directory as today" (once per lookup), not once per boundary; test 1's `f₁` defined as a flow and checked against the crate code on test 1's own keys and batches. | §6, §11 (1), hand-back |

## 22. Review r6: disposition

| Finding | Taken? | Where |
|---|---|---|
| **B11** the restore audit fails on stale entries; no deletion rule | Taken as the reviewer proposed. Canonical deletion (a page whose subtree holds 8 keys or fewer collapses into a leaf; the subtree reads count in the budget; the enqueue recomputes). A stale-aware audit for resource under the limit: collect below-cut entries, require window entries to equal the window's newest, rebuild from both and compare roots. Other plugins keep the exact audit. Test 30 restores through the checked wrappers after a close, after each prune step and when done. | §5, §7, §11 (30), §16 (D32) |
| **B12** the slot keeps a replaced root | Taken. `ArchiveScopeSlot::get`/`insert` keyed by `(namespace, root id)`; each lookup takes the root id from the state it reads; two root reads in a closing boundary that looks up on both sides. Test 30's closing-boundary case. | §6, §11 (30), §16 (D33) |
| **B13** F372 deletes in-force pages, or never deletes them | Taken, second option. `superseded_filter_pages` names only earlier staged pages; in-force pages the build replaced are listed nowhere, stay marked until the close and are removed by the month's sweep; the close stays O(1). `live_resource_archive_filter_pages` covers both trees. Test 1's exact check holds after each sweep; test 12 and test 30 (F372 after every step, fresh restore and strict prefill between build steps and after the close). | §5, §7, §11 (1, 12, 30), §16 (D34) |
| **B14** prune without route, guarantee, cursor or room; 3.5× cost | Taken, with CM Design's note. A prune pass in the root (`cut_revision`, `cursor`, `pruned`), opened at each close; a step's walk goes on from the cursor; prune-only steps with no advance open (`open: bool` on the prepare); 16,384 keys a commit (`PruneExceedsCommit`); `PruneMisplaced`; the cost restated at about 0.7 KB written and 0.85 KB read an entry; the host prunes before each month-end save, and test 1 asserts no stale entry at each save and the first month after the first cut against 15 % (review r6's model: 2.3 % and 4.5 %). | §3, §5, §11 (1, 30), §12, §13, §16 (D35) |
| **S29** the first full index rebuild | Taken by removing it. Entries without `r` read as before the new root field `first_limited_revision`; on such a root a cut must be the previous cut or at least that revision (`CutMisplaced`); the default holds the cut until the line passes it. No O(archive) step remains. | §3, §11 (30), §16 (D36) |
| **S30** `selected` starves the advance | Taken, second form of the first option: `selected` beyond the previous receipt fills after the advance's units, so the bound's case holds. | §5, §11 (30) |
| **S31** mixed scale; missing costs | Taken. The build inserts every leaving `Outcome` and `Loss` key (no index reads; the staged filter depends only on the leaving range). Two consistent tables: scale A (test 1's, 2,000 records and 1,000 keys a month) about 4-7 steps a month, which holds; scale B (30,000 and 15,000) about 25-28 steps plus about 8 ordinary commits against about 30 boundaries, which fails and goes to CM Design with CM's measured rate. Test 26 reports both and CM's rate. | §5, §11 (26), §13 |
| **S32** test 30 has no oracle | Taken: the no-byte-limit oracle run (answers, filter roots, and lookup roots after both prune), the explicit sample, boundary-level checks, checked-wrapper restores, F372 with fresh restore and strict prefill, the closing-boundary duplicate, a fork mid-build, `n` = 4,096, the host's prune, S29's cut rule; replay without drops or sweeps. | §11 (30) |
| The pause | Taken, with CM Design's note (stating it is enough): the line assumes a monthly advance; catching up takes two advances; revision 6's "first advance after the pause" withdrawn; release notes state it. | §5, §13, §16 (D37) |
| **N23** stale text | Fixed: `ResourceArchiveAdvanceV1` shows its fields; the close no longer "rebuilds the index"; test 1 names the step budget; the large catch-up is the second advance. | §3, §5, §11 (1) |
| **N24** split at the write limit (optional) | Taken: a chunk splits a blob's keys at `max_write_bytes`, so a forced step passes the budget only by one blob's read (about 15 ms per 4 MB). | §5, §16 (D22, D36) |
| **N25** test 27's fork case | Taken: the root is toggled in the shared store while F runs; loads are counted per fork and per thread. | §11 (27) |
| **N26** "only the close changes an answer" | Taken: "a lookup answer"; a carry changes admission answers of the keys it carries. | §5, §16 (D29) |

## 23. Review r7: disposition

| Finding | Taken? | Where |
|---|---|---|
| **B15** an entry without `r` has three values | Taken as the reviewer proposed. One rule: such an entry reads as `F − 1` in `R`, source order, the pin check, lookups, the prune, `PrunedNotStale` and the audit. The "nothing" cut is revision 1 and fills the advance's and open record's cut fields while no cut has moved. A close that does not move the cut opens no pass. Test 30: checked restore before the first moving cut; lookups and a refused duplicate after each no-move close; a pinned pre-activation record carried at the first moving cut. | §3, §5, §7, §11 (30), §16 (D38) |
| **S33** the apply refuses a prune-only step | Taken. Step 2 refuses `open` while an advance is open, and `carried`, `build` or `closes` while none is; a commit with neither an advance nor a pass open is `PruneMisplaced`. | §5, §16 (D39) |
| **S34** no cheap host read; no "nothing due" | Taken. `resource_archive_horizon(run) -> Option<ResourceArchiveHorizonStateV1>` through `targeted_read`; `resource_archive_filter_root` kept as a sibling; the prepare returns `Ok(None)` when nothing is due. Test 30 checks both. | §5, §6, §11 (30), §16 (D40) |
| **S35** the oracle compares roots across differing histories | Taken. Cross-run comparison only to the first cutting advance: sampled answers, filter root and count. Canonical deletion checked in-run by the exact audit once the pass ends. | §11 (30), §16 (D42) |
| **S36** audit tolerance anywhere | Taken. A below-cut entry at or before the cursor, or any with no pass open, is refused; with no pass the audit is 0.30.0's. Test 30's forged `prune: None` root. | §7, §11 (30), §16 (D41) |
| **S37** first-month conditions; the always-late save | Taken. Both conditions stated in §5, §12, §13, the hand-back and the release notes; the always-late case at about 19-22 % first month and 5.96-6.2 % all-outcome mean; the mid-month case at about 51-52 %; test 1 asserts from the first save after a moved cut; §12's "after" matches. | §5, §11 (1), §12, §13, §16 (D42) |
| **S38** tables too low; no stated limit | Taken with CM Design's ruling. Scale B and the cost tables replaced by the r7 limit table and formula; scale A corrected to 4-10 steps; CM's ×3 rate at 6-13 of 30; the limit stated beside the monthly-advance assumption here and in the release notes; more than one step per boundary named as the host remedy, not built; test 26 at scale A and at the limit, dense and scattered carries, steps per advance against 30. | §5, §11 (26), §13, §16 (D43) |
| CM Design's note on revision 8 | Taken: test 26's headline is horizon steps a month (CM's STOP counts steps); the formula stays in §5; the "prune finished" read accepted; §12 and §13 state that the 15 % worst month and the 5 % / 6 % means hold only for a host that saves after the prune finishes. | §11 (26), §12, §13, §16 (D44) |
| **N27** stale text | Fixed: no "index rebuilt by a horizon commit"; "the pruned index"; the host's store holds the replaced in-force pages between a close and the sweep; §12's "after". | §3, §5, §7, §12 |
| **N28** prune apply details | Taken: `ResourceArchivePruneWalkV1 { from, to }`; pruned keys in `(from, to]`; the enqueue checks every stale entry there removed; the collapse reads sibling counts of each changed bottom interior page; a pin whose entry is stale counts as absent. | §5, §11 (30), §16 (D39) |
| **N29** B12 and B13 details | Taken: the settlement skip is the B12 check (command admission precedes the close); the prepare walks the in-force root beside the staged one, those reads in budget, and keeps 0.30.0's same-id rule for the superseded list. | §5, §11 (30) |

## 24. The build (G-140 code phase)

The design was built as written above. Review r8's S39 and N30-N34 are folded into the text (§3, §5, §11). The
build adds or settles these points; the hand-back (`run-next/handbacks/g140-code.md`) has the file map.

- **Code.** `canwu-resource`: `horizon.rs` (types, host reads, restore check, prefill, audit, admission, floor),
  `horizon_step.rs` (prepare, canonical assembly, enqueue check, the apply's checks and effects), `filter.rs` (the
  binary filter trie); `archive.rs` (lookup `r`, receipt, directory and batch fields, canonical prune deletion,
  stale-aware audit, walkers stopping at the cut); `root.rs` (the apply); `plugin.rs` (duplicate sites, marking under
  the limit, pin owner, enqueue). Kernel: `canwu-sim` `archive_pins.rs`, `archive_cache.rs`.
- **A step is a function of its plan.** The prepare chooses the selected candidates, the carried keys, the build's
  `to`, the prune walk's `to`, the opening and `closes`; one assembly derives the rest. The enqueue checks the
  opening's line and cut against the receipts they name (the apply's checks; see "The opening step" below), checks
  the carried keys, then requires the step to equal the assembly of its own plan, so every page, copy and directory
  is vouched for as §5 asks. The step's time is the design's estimate (§13), not a measurement of the build.
- **Directory horizon.** `ResourceArchiveDirectoryHorizonV1` also carries `staged_filter_root` while an advance is
  open after the commit, so marking keeps a queued step's staged tree (§7's "in each queued commit").
- **Leaving range order.** Within a revision, the build visits the directory's blobs (selected and carried) in blob
  id order, then ordinals: the source order `{ revision, blob_id, ordinal }`.
- **The step budget.** Every read is counted exactly: blobs, leaves, the lookup paths each carried or selected key
  reads (CM Design ruling, G-140 run 4 point 2), the commit directories a build walks, and the filter pages a build's
  inserts read, sized by running the filter extension in the prepare itself, key by key, as the assembly repeats it
  (code review r2, m1 and m2; this replaces the 3.7 KB a key estimate, which under-charged at about 10^6 keys).
  Filter-page writes are the extension's own count; the lookup-path rewrites (about 900 B a carried or selected key;
  a pruned leaf plus about 700 B) stay the §5 estimates. A step passes the read limit only by its progress unit or by
  the one unit it reads and turns down (§5, run 4 point 3). The budget is a host choice, never state.
  **0.34.0 (H1, H2):** the read limit also bounds the enqueue's read-back, a carry unit's read-back included in the
  unit; the lookup rewrite of a carried or selected key is computed from the index pages the prepare read, and the
  900 B a key is gone; a pruned leaf stays at its stored size plus 700 B (`resource-archive-step-estimate.md`).
- **The handle rule and one step a boundary.** A step meets `HandleOpen` while the previous commit's handle is
  unacknowledged. The retention acknowledgement does not move the source root and settles before the step when it is
  enqueued first, so the host finalizes the previous step, enqueues its acknowledgement, then enqueues the next
  step: both settle in one boundary, one step a boundary.
- **Pin participant errors.** The kernel prefixes a participant's error message with
  `ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX` and the plugin name, so the close can record
  `PinsUnavailable { plugin, code }`.
- **Dangling pins.** The close resolves pins against the pre-commit index (through the kept carry set; a pin key that
  is no lookup digest is unresolved); only when a pin is in no window entry does it read the hot state to count
  `dangling_pins`. Hot is §4's "root or hot terminal bucket": every record of a
  terminal kind the live root holds (live records, terminal records awaiting their report or archive room), the hot
  candidates and the hot terminal buckets, less what the commit archives (fix pass, review r1a R3).
- **Activation and load (fix pass, CM Design's D2 (7)).** The kernel validates a plugin's records at every restore
  and rehydration (continuation checkpoint, snapshot, the continuation gate's shadow) as at a new run's activation,
  so a refusal of "a root activated with `archive_horizon` state" refused every durable save taken after the first
  limited commit. It is removed, as step A's Decision 3 removed its own: a root carrying horizon state is accepted
  whenever the state validates (`validate_archive_horizon`), and the engine still creates the state only at the first
  commit applied under the limit. Test `gap_g140_horizon_save_load` saves after the first line, mid-advance and with a
  prune pass open (continuation checkpoint) and mid-advance (full snapshot), loads, continues, and matches the
  unbroken run's state and head hashes.
- **Format.** Resource state format 10 does not read a format-9 save: the load refuses it with a typed error,
  `ErrorCode::InvalidDomainRecord`, "resource runtime format version is unsupported" (`ResourceState::validate`, run
  at every restore). No migration, as the same-version rule has it.
- **One read a step (fix pass, review r1a R1 and R4).** A step's prepare, its enqueue check and its apply check each
  read through one per-step reader: every directory, lookup page and source blob is decoded and authenticated once
  a step, however many keys it serves. A carry chunk's keys share their blob's single decode; the enqueue keeps the
  byte-equality check of deviation 3 against an assembly from that reader.
- **The opening step (fix pass, review r1a R2).** The prepare finds the line by a binary search over the revisions
  after the line in force (commit dates never fall as revisions rise), reading a commit's receipt only when the
  search asks for its date: the directory chain from the head down to the search's lowest probe, and for each probe
  the membership pages of the commit after it and one receipt blob. Those reads are the step's first unit, charged
  to `max_read_bytes` and always taken. The enqueue no longer reads the window: it checks the opening as the apply
  does, against the receipts the opening names (the line's, the one before it, the cut's), which by the dates'
  monotonicity is the line the prepare draws at `before`.
- **Forced units (fix pass; CM Design's D2 (5)).** The step budget is a target: each part's first unit is always
  taken, so a step passes a limit by at most one unit. The first carry blob is always taken when the chunk is empty,
  even where a build unit would have fitted (deviation 5, worded as review r1a has it); the first leaving record of
  the build, the first prune leaf when no advance is open, and the opening's line search are taken likewise. Such a
  step is *forced*. Its time counts against the 100 ms line like any other step's: test 26 prints every applied
  step's enqueue time, marked forced or not, and names any step over 100 ms, forced or not.
- **The estimate (CM Design's D4).** Blob, leaf and line-search bytes are counted exactly; lookup-path and
  filter-path rewrites by §5's estimates. Test 26 prints, per step, the prepare's estimated read and written bytes
  beside the enqueue's measured ones (`prepare_resource_archive_horizon_estimated`, a hidden diagnostic read, not a
  host contract), so an estimate that undercounts shows. **0.34.0 (H1, H2):** the estimate gains `read_back_bytes`;
  on carry, filter and opening steps the write charge and the read-back charge are exact, and only pruned leaves are
  still estimated.
- **Cache tiers (fix pass, review r1a R5).** `ArchiveObjectCache` runs two clocks, as §6 says: leaf filter pages are
  evicted first, interior pages only once no leaf is left (`ArchiveObjectTier`, `insert_in_tier`).
- **Pin participant names (deviation 6, worded as review r1a has it).** `PinsUnavailable.plugin` is the error
  message's text between the prefix and the first `": "`; a plugin name that itself contains `": "` is recorded
  truncated. Diagnostic only and deterministic.
- **Kept carry set (CM Design's ruling on the carry set, (a)).** An open advance keeps `carry`
  (`ResourceArchiveCarryV1`) in the root's horizon state, inside format 10: every pinned key, placed against the index
  for the advance's range as `leaving` (with its index entry), `staying` or `unresolved`.
  - The advance opens with it empty. The opening step's prepare still finds `R` from every pin (an always-taken unit,
    as before); every later step takes its chunk from `leaving` and reads no pin's entry, so the per-step pin unit is
    gone.
  - The resource plugin reconciles it with the pins the kernel collects while the advance is open: in its report
    phase, and at the closing step's apply, which checks every pin against it (`PinNotCarried`). A reconcile looks up
    only keys pinned since; a key it already places is never looked up again; an unpinned key leaves.
  - Applied commits move what they carry or archive to `staying`. Nothing else moves a placed key while the range
    is fixed.
  - The report system is event-driven, so it runs in every boundary with admitted ingress or events, each horizon
    step's boundary among them. A participant whose own scheduled system changes its pins in a boundary with
    neither is placed at the next such boundary, and always at the close. A participant that fails leaves the set as
    it was.
  - `check_resource_archive_restore` recomputes the set once at load from every pin it holds, looked up afresh, and
    refuses any difference: `InvalidDomainRecord`, "resource archive horizon state keeps a carry set that differs
    from the index", naming the first pin. It does not compare the kept pins with the run's own, which can be a
    boundary ahead, so a valid save is never refused for that (D2 (7)).
  - `recompute_resource_archive_carry(state, store, pins)` gives the set from the run's pins, for a host or a test
    to compare.
  - The set costs state while the advance is open: about 240 bytes a leaving key, about 70 bytes each other pinned
    key.
  - Test `gap_g140_horizon_save_load` pins, unpins, commits, carries and prunes in mixed order through two moving
    advances. After every boundary it asserts the kept set equals the recomputed one and the restore check passes,
    across a continuation save and a full snapshot taken mid-advance.
- **Economy pins (CM Design's D1).** Economy `AuthorizeResourceConsumption` refuses an intent whose operation key's
  resource outcome is archived behind the line or the cut (§4: no Canwu plugin first holds such a record), as the
  command's recorded refusal (`idempotency_conflict`), never a failed boundary; the economy's semantic hash string
  gains that clause.

