# Resource lifecycle settle: linear in passes (G-142)

Status: approved by CM Design 2026-12-18 and built in part (see "Build"
below): Step 1, 2a and the requester index (2c in this text), with review
r1's fixes, CM Design's fallback conditions, and review r2's fixes (per-run
fallback diagnostics, Fix 2). Step 3 lands with W1. 2b (the persistent maps)
is not built: CM Design set it aside because the downstream reads the root's
fields directly, and G-144 reaches the same end with an undo log and a running
byte count instead. G-144 is built for 0.34.0, with G-145 (the base
settlement's scans) beside it; both are in `resource-operation-undo-log.md`.

## Build (2026-12-18)

CM Design's scope was "Step 1, 2(a) and 2(b)", with "2(c), the persistent
maps" left to G-144. In this text the persistent maps are 2b and the
requester index is 2c, so the build follows the description, not the
letter:

- **Built:** Step 1 (records move aside after each packet), 2a (limits per
  operation, whole validation at the boundary's end), and the requester index
  (2c here).
- **Not built:** the persistent maps (2b here). G-144 removes the same costs
  another way, with an undo log and a running byte count (built for 0.34.0,
  `resource-operation-undo-log.md`).
- **Step 3, the window cache, lands with W1** (the scope caches of the
  resource archive, `resource-archive-horizon.md` §6), which adds the
  per-scope cache mechanism it shares. As built it differs from the Step 3
  text below in two ways: the window lives in the boundary's scope slot, so
  for the whole boundary (every phase, every plugin's system view, the
  archive pin participants) and for one command admission or one detached
  view, not for one handler call; and the view reads window objects through
  the provider directly, never through the run's object cache.

Without 2b each operation of 0.33.0 still copies the live root for rollback
and encodes it for the byte cap, so its accepted arm keeps a term in the open
demands D per pass. Measured on a quiet machine (`resource-settle-bench`,
median of 5), accepted passes went from 1.22 s to 0.63 s at 512 and from
19.9 s to 10.1 s at 2,048. CM Design's targets for the accepted arm (about
45 ms at 512 passes, 200 ms at 2,048) passed to G-144. G-144's profile then
showed that what still grew faster than the passes lay in the base settlement,
not in the copy or the encode, so CM Design closed G-144 on its own scope and
filed the base settlement as G-145. The 0.34.0 candidate met both targets in the same quiet session.
Accepted passes settled 13.0× faster than 0.33.0 at 512 passes and 51.6×
faster at 2,048, above the 8× and 25× targets. Settlement time grew 4.21×
between those sizes, below the 4.8× ceiling for G-145. The 0.34.0 entry of
`docs/versioning.md` has the full figures.

Details settled in the build and its first fix (review r1, CM Design's
fallback ruling of 2026-12-18):

- **2a's check is exact on the side that passes.** `check_operation_limits`
  (`runtime.rs`) fails whenever the whole validation would fail for a limit,
  and only on a root the whole validation refuses: it calls the same
  validations and makes the same comparisons, so it refuses for a limit, or
  for a broken invariant among those it reads (the limits, the archive
  horizon, the run budget, the leases, the external participants). When it
  fails, the whole validation runs and reports the error, so the
  `NoRoom(RootLimit)` take-back is exactly as before. A root the check
  refuses and the whole validation passes is not reachable; debug builds
  assert it (G-142 gap (c), Fix 2).
- **Debug builds keep 0.32.0's per-operation strictness.** They run the whole
  validation after each operation as well: a limit the check passed panics,
  and any other error ends the fast attempt there, so a break that a later
  operation would repair still fails the boundary, as on 0.32.0. Release
  builds validate once, at the end. The per-operation whole validation was
  already running in debug builds, so this costs them nothing more.
- **The end validation sees every record the boundary settled.** The records
  moved aside are taken back first (`ResourceRootWork::unseal`), once a
  boundary, linear in its records: about 6 ms at 2,048 passes (review r1's
  estimate from the profile, about 1.6 µs an outcome validation and 1.1 µs an
  entry encode).
- **Any failure of the fast attempt falls back to the per-operation path.**
  The fallback settles the boundary again from its start state (a new work on
  the live root the view holds; nothing of the fast attempt reaches it),
  validates each operation in full, moves nothing aside, and keeps the
  requester index (up to 0.34.0; since G-146, in 0.35.0, it keeps none and
  scans the demands, `resource-operation-undo-log.md`). A failure names the first operation that broke an
  invariant: `resource operation `<key>` broke a resource invariant: …`. Only
  this pass names operations. Its result is the boundary's. It reads the view
  and the admitted packets only, so a replay falls back the same way.
- **The fallback is never silent, and its diagnostic is the run's own**
  (Fix 2, CM Design's ruling). Each fallback leaves the run's host the plugin
  host diagnostic `canwu.resource.settle_fallback.v1`
  (`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`), whose detail is a
  `ResourceSettleFallback` in JSON. The resource system writes it through
  `SimulationView::record_host_diagnostic`; the runtime takes what a handler
  wrote into the run after the call returns, on `Ok` and on `Err`, so a
  failed boundary keeps it. A host reads the run's diagnostics with
  `Canwu::plugin_host_diagnostics` or `CompactedCanwu::plugin_host_diagnostics`
  and the resource view of them with
  `canwu_resource::resource_settle_fallback_count(diagnostics)` and
  `canwu_resource::resource_settle_fallbacks(diagnostics)` (among the latest
  64 diagnostics the run keeps). They live beside the run's state, never in
  it, like boundary profiles: they are not saved, a restored or forked run
  starts with none, two runs in one process never see each other's, and
  what a run records is a function of its input (a replay records the same
  again). A failed boundary commits no event, and a new simulation event
  type would change the plugin's registered contract, so a diagnostic, not
  an event, carries it. CM's adoption print treats a count above 0 as a
  STOP. Valid input never falls back. The run counts diagnostics by plugin
  and name (Fix 3), so another plugin that records the same name cannot
  raise the resource count, and their memory is bounded: 256 (plugin, name)
  counts, 64 diagnostics kept whole and 64 per handler call, names cut to
  128 bytes and details to 64 KiB. A diagnostic refused at a cap is counted
  in `PluginHostDiagnostics::uncounted`; the resource count is exact while
  that is 0.
  **A fallback whose settlement proposes means that the fast path diverged
  from the per-operation path: that is a bug in the fast path.** Debug builds
  panic on it; release builds keep the per-operation result and the
  diagnostic (`failure: None`) records it.
- **The per-operation path is production code.** It is the fallback of every
  build, behind no `#[cfg(test)]`. 0.32.0's path itself (no index, no
  fallback) stays reachable from the crate's unit tests only
  (`settle::switch`), and `src/settle_tests.rs` settles the same runs on it,
  on the fast path, and on the fallback forced on valid input, and requires
  byte-identical results. A second test switch skips the debug build's
  per-operation whole validation, so the fault tests also run the route a
  release build takes.
- **The requester index sits in the state,** so each operation's rollback copy
  and byte count copy it: two copies of D ids an operation, small beside what
  those copies already cost in the accepted arm. (That is 0.33.0. Since G-144,
  in 0.34.0, the fast path takes neither copy, and a take-back restores the
  index from the demands it restores; `resource-operation-undo-log.md`.)

## Problem

G-142 (CM Design, Canwu perf, 0.33.0): one boundary settles N allocation
passes, each a fresh operation key with `candidate_limit: 1`, all due at the
same instant. The resource plugin's `settle-resource-lifecycle-v1` handler
(`crates/extensions/canwu-resource/src/plugin.rs:1301`, DomainDeltaProposal)
takes over 99 % of the boundary, and its time grows as N²:

| N | Rejected | Accepted (one stock account, one open Pooled demand of 1 per requester) |
|---|---|---|
| 256 | 130 ms | 752 ms |
| 512 | 483 ms | 2,206 ms |
| 1,024 | 1,889 ms | 7,249 ms |
| 2,048 | 7,680 ms | 26,425 ms |

(`run-next/reviews/g140-owed-measure-report.md`, Measurement 2. The archive
horizon makes no difference.)

## Cause

Every operation a packet settles goes through
`ResourceState::settle_operation_measured` (`runtime.rs:2978`). Each call does
three things whose cost is proportional to everything in the working root,
and the working root keeps every record that earlier packets of the same
boundary settled:

1. **A whole-root copy for rollback:** `let mut before = Some(self.clone())`
   (`runtime.rs:3029`). `ResourceState` holds its records in
   `std::collections::BTreeMap`s, so the copy and its drop are O(root).
2. **A whole-root validation:**
   `self.validate_within(self.limits.operation_state_bytes())`
   (`runtime.rs:3155`, body at `runtime.rs:8561`). This includes:
   - `outcome.validate()` for every attached outcome (`runtime.rs:8858`). Each
     call recomputes two canonical digests (`model.rs:1181`).
   - `terminal_archive_record` for every attached archive candidate
     (`runtime.rs:9038`).
   - the demand, index and reservation checks (`runtime.rs:8569`–`8780`).
   - `encoded_root_bytes()` (`root.rs:1878`). This clones the whole state
     again, encodes every attached hot terminal record to count its bytes
     (`split_parts`, `root.rs:1777`), and then encodes the live root.
3. **A recount of the continuation** (`refresh_continuation`). This one is
   small here.

A boundary starts with no hot terminal record attached (G-120/G-125 partial
root). Each pass, though, adds its own outcome to the working root as an
attached archive candidate. Applied passes also add a live reservation and an
allocation leg. Pass k therefore copies, validates and encodes about k earlier
outcomes, so N passes cost about N²/2 record-validations. The temporary
counter `attached outcomes at validate_within` averaged exactly N/2 at every N
measured (64.5, 128.5, 256.5, 512.5).

In the accepted arm there is a second, separate term. The fixture opens one
demand for each requester, so the number of open demands D equals N. Every
pass also does O(D) work: the live-root encode, the copy, the demand checks,
and two scans of `demand_due_index` (in `allocation_demands`, `plugin.rs:2382`,
and `allocate`, `runtime.rs:4101`). That gives D·N, which looks like N²
because D = N.

## Profile

Release build, temporary timers (removed), on a root built like the harness's
(`resource_horizon_host.rs` `opening_state`, no archive history). The
rejected-arm totals match the report to within 10 %. The accepted arm is
lower because the root carries no archive history. There are 5 samples per
cell; the figure is the median. The handler time comes from the kernel's
boundary profile. Each share below is a share of the handler time.

### Rejected arm

| N | Handler | validate_within | of it: outcomes loop | of it: encoded_root_bytes | of it: candidates loop | Rollback copy | Rest |
|---|---|---|---|---|---|---|---|
| 128 | 30.5 ms | 24.2 ms (79 %) | 10.9 (36 %) | 9.6 (31 %) | 3.7 (12 %) | 1.8 ms (6 %) | 4.5 ms |
| 256 | 116.9 ms | 98.4 ms (84 %) | 45.5 (39 %) | 36.6 (31 %) | 16.1 (14 %) | 7.4 ms (6 %) | 11.1 ms |
| 512 | 432.8 ms | 375.6 ms (87 %) | 173.9 (40 %) | 139.3 (32 %) | 60.5 (14 %) | 29.1 ms (7 %) | 28.1 ms |
| 1,024 | 2,149.7 ms | 1,884.1 ms (88 %) | 858.6 (40 %) | 717.1 (33 %) | 301.6 (14 %) | 149.2 ms (7 %) | 116.4 ms |

Inside `encoded_root_bytes` at N = 1,024: encoding the attached entries took
561 ms (26 %), the second state copy 148 ms (7 %), and the live-root encode
6 ms. A repeat run gave 32.7, 107.9, 426.1 and 1,724.3 ms (same shares, ±1
point).

### Accepted arm (D = N)

| N | Handler | validate_within | of it: encoded_root_bytes | of it: outcomes loop | of it: demand checks | of it: reservation checks | Rollback copy | Allocation scans |
|---|---|---|---|---|---|---|---|---|
| 128 | 88.3 ms | 60.7 (69 %) | 36.3 (41 %) | 11.0 (12 %) | 5.6 (6 %) | 4.1 (5 %) | 8.9 (10 %) | 7.5 (8 %) |
| 256 | 334.6 ms | 240.4 (72 %) | 130.8 (39 %) | 45.7 (14 %) | 25.2 (8 %) | 18.8 (6 %) | 38.7 (12 %) | 24.8 (7 %) |
| 512 | 1,591.8 ms | 1,175.9 (74 %) | 647.9 (41 %) | 212.4 (13 %) | 122.2 (8 %) | 96.0 (6 %) | 185.5 (12 %) | 105.4 (7 %) |
| 1,024 | 8,011.9 ms | 5,893.0 (74 %) | 3,364.8 (42 %) | 973.9 (12 %) | 599.1 (7 %) | 450.2 (6 %) | 993.8 (12 %) | 457.8 (6 %) |

Inside `encoded_root_bytes` at N = 1,024: the state copy took 1,009 ms (13 %),
the live-root encode 1,344 ms (17 %), and encoding the attached entries 637 ms
(8 %). A repeat run gave 88.5, 317.2, 1,257.3 and 5,177.2 ms. "Allocation
scans" is `allocation_demands` + `attach_demand_sources` + `allocate`.

### Separating the two terms

With the open demands fixed at D = 1,024, the accepted arm took 470, 896,
2,020 and 6,007 ms for N = 128, 256, 512 and 1,024. That is about 3.6 ms a
pass at the start: the D term, about 3.5 µs per open demand per pass. Each
further pass already settled adds about 4.9 µs per pass. In the rejected arm
that figure is about 3.2 µs: 2.85 µs in validation and 0.22 µs in the copy, for
each earlier outcome.

### What grows as N²

Per call, `validate_within` took 189, 384, 734 and 1,840 µs in the rejected
arm. It doubles with N, as the attached-outcome counter does, so the total
grows as N². The rollback copy (14, 29, 57 and 146 µs per call) does the same.
Everything else in the handler is flat per pass: the packet's attach
(9–17 µs), the request digest and duplicate check (about 1 µs), the outcome
record (2–3 µs), the allocation itself in the rejected arm (0.1 µs), and the
end-of-boundary validate and persist (once, 2–28 ms).

## Proposal

There are three steps. Step 1 is the G-142 fix. Step 2 is needed only for
accepted passes to be linear. Step 3 is the archive window cache CM Design
asked about.

### Step 1 (the G-142 fix): seal settled hot terminal records after each packet

After each packet settles, `settle_lifecycle_on` (`plugin.rs:2494`) calls a
new `ResourceRootWork::seal()`. It does to every hot terminal archive
candidate now attached exactly what `split_parts` does when the root
persists:

- build its `ResourceHotTerminalEntryV1`;
- add its encoded length to `hot_terminal.bytes` (the inverse of
  `attach_keys`, `root.rs:3143`);
- detach it from the state (`detach_hot_terminal`);
- keep the entry in a new work-level map, `held: BTreeMap<key, entry>`.

`attach_keys` takes a held record back before it reads a bucket, and adjusts
the bytes the same way. `persist` writes held entries as it writes attached
ones today. They are compared against the bucket entry first read, and a new
key goes to its hashed bucket.

Records waiting in `terminal_archive_waiting` are not candidates and stay in
the live root, as today.

After this, a record settled by an earlier packet of the same boundary is
handled exactly like one settled in an earlier boundary. It is out of the
working root, and a later packet that reads it attaches it by key or by name
under the existing rules (`resource-root-write-cost.md`, "A boundary reads and
writes what it touches"). The copy, the validation and the byte count of
every later operation stop paying for it. Each record is encoded once, at its
seal, instead of once per later operation.

The per-packet cost is the records that packet attached or created, a
constant here. The whole-root path of the debug-build check (`plugin.rs:2038`)
does not seal. It therefore keeps checking the sealed partial path against
the unsealed whole root for every packet kind.

**What Step 1 removes:**
- **Rejected arm:** the whole N² term (validation, encode, copy). What is left
  is about 30–50 µs a pass, plus the end-of-boundary validate and persist.
- **Accepted arm:** the share of that term that comes from terminal records,
  about a third of today's time. Each applied pass still adds a live
  reservation and allocation leg, which stay in the live root by design. Every
  operation also still copies, validates and encodes the live root, which is
  O(D + live records).

### Step 2 (only needed for accepted passes to be linear): per-operation work independent of the live root's size

- **2a. Per operation, check limits only.**
  - Replace the per-operation `validate_within` with
    `check_operation_limits`. It returns `LimitExceeded` exactly when
    `validate_within` would: every count bound, the due-entry bound, the
    holder bounds, the access grant bound, the hot terminal budgets, and the
    byte cap. The status-filtered counts (active demands, reservations and
    legs) come from counters kept alongside, not from scans.
  - The full `validate()` still runs once at the end of every boundary that
    changed the root (`settle_lifecycle_on` in `plugin.rs`, after the records
    moved aside are taken back) and in the invariant system.
  - As built, debug builds also run the full `validate_within` after each
    operation whose limit check passed: a limit error there panics (the check
    missed it), and any other error ends the fast attempt at that operation.
    Where the check fails, the full validation decides as before, and debug
    builds assert that it fails too. So the test suites keep checking every
    operation.
  - Removes about 15–20 % of the accepted arm (demand, index, reservation and
    observation checks).
- **2b. O(1) rollback copy, and the byte count from the change.**
  - Hold `ResourceState`'s record maps and sets in
    `canwu_core::collections::PersistentOrdMap`/`PersistentOrdSet`. That
    covers demands, reservations, allocation legs, transfers, outcomes,
    fulfillments, consumptions, losses, the due, expiry and
    reservation-by-demand indexes, and the archive candidates. Values with
    heap data are held in `Arc`. AGENTS.md already asks for this, and the
    runtime did the same for its own state in 0.18.0
    (`runtime-state-copies.md`).
  - `before = self.clone()` becomes O(1).
  - The byte cap is kept as a running total. Each operation adds or removes
    the encoded lengths of the entries that `imbl`'s `diff` reports between
    `before` and the result. That diff skips shared nodes, so its cost is
    O(changes · log n). `encoded_root_bytes` stays the reference in debug
    builds and at the end of the boundary.
  - This needs serde for `PersistentOrdMap`/`PersistentOrdSet` in canwu-core
    that encodes and decodes byte for byte as `BTreeMap`/`BTreeSet` do. Today
    only `PersistentList` has serde.
- **2c. A requester index for allocation.**
  - Add a derived, unpersisted `demands_by_requester` index.
  - `allocation_demands` (`plugin.rs:2382`), the authority check and the
    candidate scan of `allocate` (`runtime.rs:4089`, `runtime.rs:4101`) read
    the requester's demands from it instead of walking `demand_due_index`.
  - Removes about 6 %, and with it the D factor of the allocation itself.

Steps 2b and 2c also remove the rollback copy (7 %) and the drop of the copy
from the rejected arm. Step 1 leaves those per-pass costs flat there, so they
matter little.

### The archive window read in each duplicate check (CM Design, 2026-12-18)

CM Design measured that each pass's duplicate check reads the archive window
before any filter walk, with the horizon on or off. That costs about 17.5 µs a
key, about 36 ms per 2,048 passes.

**This is a separate, linear cost.** It is not part of the N² term:

- **Where it runs:**
  - `operation_key_holder` (`plugin.rs:620`) asks the archive only after the
    hot outcome map misses, and only when
    `archive_head.directory_root` is set.
  - Each call then runs `lookup_terminal_record` (`horizon.rs:796`) →
    `window_entry` (`horizon.rs:700`).
  - That loads, decodes and authenticates the lookup directory
    (`load_resource_archive_directory`, `archive.rs:1975`).
  - It then walks the lookup index from its root, loading, decoding and
    authenticating each page on the key's path
    (`find_resource_archive_lookup_entry`, `archive.rs:2546`).
- **Why it is flat:** the view serves the bytes from the run's archive object
  cache, but nothing keeps the decoded, authenticated directory or pages
  between keys. So every pass pays one directory read and about one page read
  per level of the index. That depends on the archive's size, not on how many
  passes the boundary has already settled.
- **Why the profile above does not show it:** the profile's root has no
  archive history (`directory_root` unset), so its duplicate check stopped
  at the hot map, about 1 µs a pass. In the report's setup the 17.5 µs is
  already inside the totals: about 0.5 % of today's 7,680 ms.
- **After Step 1 it matters:** it becomes about a quarter to a third of the
  remaining time in the rejected arm.

**Step 3 (a cheap win): cache the window per boundary.**
- One `settle_lifecycle_on` call keeps a cache, keyed by content id, of the
  decoded and authenticated lookup directory and lookup pages it has read.
  The objects are content-addressed and immutable, so a hit gives exactly the
  answer a reload would.
- The directory root does not change between packets in the same boundary
  unless an archive commit applies. Archive maintenance settles first, so the
  cache starts after it; keying by id makes this safe in any case.
- The cache lives inside the handler call only. It is never persisted, never
  shared across boundaries, and does not touch the engine's object cache.
- `archive_reads::load` still sees each first load. The debug replay serves
  recorded objects by (namespace, id), and a second run that loads less
  still gets the same objects.
- The same cache serves `lease_identity_refusal` and the other
  `archived_*_in_view` readers in the same call.
- **Expected:** one directory decode per boundary, and each interior page
  once. A fresh key then costs its key digest, a walk over cached pages, and
  at most one leaf-page decode. That is a few µs instead of 17.5 µs (an
  estimate, to be measured). The harness's `resource-owed-profile` boundary
  measurement would show it.
- **State, format, hash, results:** no change.

### Expected effect

These are estimates for the report's own setup, scaled from the shares above,
not measured. The Step 1 column includes the archive window read at today's
17.5 µs a pass.

| | Today | Step 1 | Steps 1 + 3 | Steps 1 + 2 + 3 |
|---|---|---|---|---|
| Rejected, N = 512 | 483 ms | ~35 ms | ~27 ms | ~22 ms |
| Rejected, N = 2,048 | 7,680 ms | ~135 ms (≈ 65 µs a pass) | ~105 ms | ~85 ms |
| Accepted, N = D = 512 | 2,206 ms | ~1.5 s | ~1.5 s | ~45 ms |
| Accepted, N = D = 2,048 | 26,425 ms | ~17–18 s (D·N and the live-record term remain) | ~17 s | ~170–220 ms |

The small residual growth of the packet attach (9 → 17 µs a call from
N = 128 to N = 1,024) is a log factor in the work's maps. With Steps 1 and 2
the settle is O(N log N).

## State, format, hash and recorded results

Stated for each step:

- **Authoritative state: unchanged.**
  - Step 1 moves records between the working root and the boundary's held
    entries inside one handler call. The proposed directives, including every
    record write, are the same as today.
  - Step 2a decides each operation's `NoRoom(RootLimit)` exactly as today.
  - Step 2b changes the in-memory collection type only.
  - The new `held` map, the counters and the requester index are never
    persisted.
- **Persisted format: unchanged.** The formats are: live root (resource state
  format 10), hot terminal bucket (2), live bucket (3), snapshot, continuation
  and paged checkpoint, and journal. Step 2b holds only if the persistent maps
  encode byte for byte as `BTreeMap` does. A test proves that (below), so no
  format number moves.
- **Semantic hash: unchanged.** `RESOURCE_SEMANTIC_HASH` must change when
  handler behaviour changes, and these steps change only how fast the same
  behaviour is computed. The crate version, recorded in snapshots, moves with
  the release as always.
- **Recorded results: unchanged.** Outcomes, skip, deferral and settlement
  events, outcome and record digests, and the bytes of every written record
  are the same for the same inputs.
  - One difference is not a recorded result: today an invariant violation
    (an engine bug) fails the boundary at the operation that caused it.
    Under 2a, a release build finds a violation that is not a limit at the
    boundary's end validation, or wherever else it surfaces first, and the
    fallback then fails the same boundary at the operation that caused it,
    named in the error text. Debug builds find it at the operation.
  - **Known limit (release builds only; accepted by CM Design for the
    0.33.0 notes).** A break that a later operation of the same boundary
    repairs commits in a release build only if no operation from the break
    up to the repair fails its limit check (a limit reached, or a break
    among the invariants the check reads). If one does, that operation's
    whole validation reports the break, the fast attempt ends,
    and the fallback fails the boundary naming the operation that broke the
    invariant. If none does, the boundary commits the repaired root, which
    passes the end validation; the operations between the break and the
    repair settled on a broken root, and nothing records that the break
    happened. 0.32.0 fails the boundary at the operation that broke the
    invariant in both cases. Debug builds fail it in both cases too: at that
    operation when the root with records moved aside shows the break, and,
    for a break visible only against a
    moved-aside record, through the debug whole-root comparison, as a
    `PluginPanicked` failure that names no operation (Fix 3, R3-N4). The
    break is an engine bug, not input a host can send.
  - In canwu-resource no caller turns such an error into a skip event. Every
    `settle_*` result goes through `map_err(resource_canwu_error)?`. So no
    recorded skip moves.
- **Public API:**
  - Step 1: none.
  - The fallback's diagnostic (Fix 2), all additions:
    - canwu-sim, re-exported by canwu-api: `PluginHostDiagnostic`,
      `PluginHostDiagnostics` (`count(plugin, name)`, `total`, `is_empty`,
      `recent`, `dropped`, `uncounted`), `MAX_RETAINED_PLUGIN_HOST_DIAGNOSTICS`
      (64), and since Fix 3 `MAX_PLUGIN_HOST_DIAGNOSTIC_KEYS` (256),
      `MAX_PLUGIN_HOST_DIAGNOSTIC_NAME_BYTES` (128) and
      `MAX_PLUGIN_HOST_DIAGNOSTIC_DETAIL_BYTES` (64 KiB),
      `SimulationView::record_host_diagnostic`, and the `&self` readers
      `plugin_host_diagnostics` on `Simulation`, `CompactedSimulation`,
      `Canwu` and `CompactedCanwu`. No `CanwuRun` trait method.
    - canwu-resource: `RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`,
      `ResourceSettleFallback` (now `Serialize`/`Deserialize`, with
      `from_diagnostic`), `resource_settle_fallback_count(&PluginHostDiagnostics)`
      and `resource_settle_fallbacks(&PluginHostDiagnostics)`. Fix 1's
      process-wide `resource_settle_fallback_count()` and
      `recent_resource_settle_fallbacks()` are gone; neither was released.
  - Step 2b changes the types of `ResourceState`'s public record fields, a
    breaking change for hosts that read them. The harness does
    (`root.outcomes.get`). Under the same-version policy that is allowed, but
    it is listed.
  - Step 2b adds serde impls to canwu-core's collections. That is an
    addition.

## Determinism

Everything stays in ordered collections. `held` is a `BTreeMap`, the
persistent maps iterate in key order, and the counters are integers.

Equality with today's results is proven by:

- **The existing debug-build whole-root check** in
  `settle_resource_lifecycle` (`plugin.rs`). Every resource, production,
  economy, force-supply and fiscal suite already runs it. The whole root does
  not seal, so it checks Step 1 on every packet kind. A missed re-attach of a
  held record shows up as a proposal mismatch.
- **The unit differential in `src/settle_tests.rs`** (as built; it replaces
  the integration test this proposal first planned, which was never
  written). It settles the same runs three ways, on 0.32.0's path, on the
  new one, and on the fallback forced on valid input, and requires
  byte-identical receipts, head and state hashes, root encodings, outcomes,
  skips and events:
  - on the canonical limits: rejected and applied passes, a resend and a
    taken key in the same boundary, a demand that expires at the instant,
    two cancels of one demand in one boundary, a pass behind those cancels
    that reads its requester's demands after one of them moved a demand
    aside, an archive commit with passes
    behind it, an archived resend and taken key, and a horizon cut;
  - under a hot outcome budget of four: passes refused mid-boundary as
    `ArchiveBacklog`, a resend after the refusals, and a commit that makes
    room;
  - under a byte cap measured from the old path, so that pass 5 of 8 is
    refused as `NoRoom(RootLimit)` and every later one is taken back, then a
    resend of the first pass;
  - under a completion lease (gap (a), Fix 2): a transfer that starts under
    its lease, a second transfer under the same identity, a cancel that
    closes a demand and moves its leg aside, and a transfer of that leg in
    the same boundary. Consumption is not in it: a consumption enters only
    through a provider's adapter packet, which the G-140 fixture has no
    provider for.

  Each comparison counts what each path did (records moved aside and taken
  back, operation checks by mode) and reads each run's own fallbacks from
  its host diagnostics; it requires that both ran as claimed and that
  neither fell back. A save and restore between boundaries (gap (d)) settles
  the next boundary byte for byte as the unbroken run that made the same
  save, with no fallback on either. The rule tests require a broken
  invariant, in the live root or in a record that moves aside, and with a
  later pass refused at the byte cap, to fail the boundary naming the
  operation that broke it, through exactly one fallback of its own run, on
  the route a debug build takes and on the one a release build takes; and
  two runs in one process to keep their own fallbacks, with a fork and a
  restore starting with none.
- **`tests/resource_budget_skip.rs` (gap (b), Fix 2):** a plugin-scheduled
  production output batch behind an outcome that an earlier packet of its
  boundary recorded: it applies with room to spare, and is deferred as
  `ArchiveBacklog` when that outcome takes the last slot it needed.
- **A false positive of the limit check (gap (c))** is not reachable (see
  2a above); debug builds assert it.
- **For Step 3,** a test on a root with an archived window:
  - a resend of an archived key settles `ThisRequestInArchive`;
  - another request under that key is skipped as taken;
  - a fresh key settles.
  The G-140 archive suites (`gap_g140_resource_archive_horizon.rs`,
  `gap_g52_resource_archive_lookup.rs`) give the same answers.
- **For Step 2b, a canwu-core test** in
  `crates/foundation/canwu-core/tests/persistent_collections.rs`. It encodes
  maps and sets of several key types both ways and compares the bytes and the
  decode errors (duplicate keys, wrong order).
- **The perf harness:** a `resource-filter-profile`-style entry at N = 256 …
  2,048 for both arms, with D fixed and with D = N, shows the per-pass time
  flat after the fix.

## Same pattern elsewhere (listed, not measured)

**canwu-resource:**
- Every packet kind that settles an operation goes through
  `settle_operation_measured`, so all of them pay the same per-operation copy
  and validate. That covers the tracked command, adapter, completion,
  deferred, rescope, capacity, budget revision and expiry tick packets.
  Step 1 covers them all.
- `settle_output_batch` (`runtime.rs:2840`) copies the whole state once per
  batch and validates once per batch: the same O(root) per packet.
- `expire_selected_demands` (`runtime.rs:8318`) copies once per sweep and
  validates once per halving. There are at most two sweeps a boundary.
- The other boundary systems run once per boundary:
  `validate-resource-invariants-v1` and `maintain-resource-summary-v1` call
  `validate()` once, and `materialize-resource-reports-v1` validates once
  (`plugin.rs:4168`, `4449`). They are linear.
- `settle-resource-lifecycle-v1` is the plugin's only DomainDeltaProposal
  handler.

**canwu-production, `apply_production_ingress`** (`canwu-production/src/plugin.rs:834`,
DomainDeltaProposal):
- `settle_operation` copies `root.state` and calls `candidate.validate()`
  on the whole production state for every operation (`plugin.rs:1290`,
  `1314`).
- So do output acknowledgements (`1068`), the two other packet paths
  (`1196`, `1225`), completion steps (`1508`, `1547`) and continuation
  witnesses (`1560`, `1568`).
- This is the same O(root) per packet. It is bounded per boundary by
  `max_operations_per_boundary`.
- Unlike the resource plugin, a `validate()` error there is a recorded
  rejection, so a fix must keep validation errors per operation.

## Risks

- **A held record not taken back** by a later packet that reads it would
  answer as absent, for example a duplicate key read as free. The attach
  rules already cover records from earlier boundaries, and the debug
  whole-root check catches a miss. The new test covers same-boundary
  resends.
- **A sealed record changed later in the boundary.** For example, a closed
  demand fulfilled by a transfer. The later packet attaches it, changes it,
  and it is sealed again. `persist` compares the final entry with the one
  first read.
- **`hot_terminal_records_attached()`** becomes false partway through a
  boundary for a root that started with no hot records. Validation then takes
  the `covers` path, as it does for any partial root. This changes no
  outcome.
- **Step 2a's limit list must be complete.** The debug classification
  assertion catches a missed `LimitExceeded`, and the byte-cap case in the
  new test pins it.
- **Step 3's cache must hold only authenticated objects,** keyed by content
  id, and must live no longer than one handler call. A forged or missing
  object must still fail the boundary with `InvalidArchive` on its first
  read. G-140 test 27 (`archive_read_error`) covers that path and must pass
  unchanged.
- **Step 2b is a large mechanical change** across `runtime.rs`, `lease.rs`
  and `root.rs` (about 20k lines): forward-only iteration, and `Arc`
  values for heap-owning records. It also needs serde in canwu-core.

## Decisions for CM Design

1. **Scope for 0.33.0.**
   - Step 1 alone fixes the rejected arm, which is test 25's base, and cuts
     the accepted arm by about a third.
   - Making accepted passes linear also needs Step 2. Step 2b is the large
     part.
   - Proposed: Steps 1 and 3 plus 2a and 2c in 0.33.0, and 2b as its own row
     if CM's boundaries settle many applied operations against a large live
     root.
   - Step 3 (the window cache) is independent of the others. It is small and
     can ship with Step 1.
2. **The accepted benchmark.** It sets D (open demands) equal to N, which
   mixes two costs. Proposed: report the accepted arm both with D = N and
   with D fixed.
3. **canwu-production.** Its apply system has the same per-operation copy
   and validate (above). Should it get its own row?
