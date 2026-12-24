# Resource operation undo log (G-144)

Status: built for 0.34.0 and reviewed, 2026-12-18. Stage 1 (the undo log and
the no-copy byte count), stage 2 (the running byte count, the once-per-boundary
comparison, the bench's copy figures) and item 1 (the count's field
comparison reuses the operation's start copy) were reviewed together with
G-145 (the reservation tally and the index-summed remainder, below) in two
rounds and a follow-up, which ended "OK to test". CM Design's answers
`<CMD-1>` to `<CMD-4>` are applied as given in the G-144 brief, and the
`<CMD-4>` reference stays copy-based (CM Design's ruling on the profile).
The integrated candidate passed the G-144 and G-145 performance checks on
2026-12-19. The corrected property test passed in both library runs and
its long release variant. Both changes shipped in 0.34.0.

G-146 (the requester index is checked in every build, and the fallback reads
none) and G-147 (a fast attempt compares before its tally and count are
dropped) are implemented in 0.35.0. They were reviewed in two rounds on
2026-12-24, and their tests passed on the same day.

## Problem

After G-142, an accepted resource pass still paid two costs that grow with
the open demands and live records, once per operation:

- **The rollback copy.** `settle_operation_measured` kept
  `let mut before = Some(self.clone())`, a copy of the whole live root, to
  take the operation back on any of three routes: the apply error (every
  rejection), the room shortage, and the `LimitExceeded` take-back.
- **The byte count copy.** `encoded_root_bytes` copied the whole state again
  and split the copy (`self.clone().split_parts()`) to count the bytes the
  byte cap bounds.

The G-144 assessment measured each at about 0.83 ms per operation at
N = D = 1,024, beside about 1.31 ms for encoding the live root.

## Design, as built

### The undo log

`ResourceState` has a new non-public field, `undo`
(`crate::undo::OperationUndo`, `#[serde(skip)]`). One call of
`settle_operation_measured` is one operation. On the plugin's fast path
(`OperationChecks::Limits`) the operation starts the log, and every write it
makes notes the prior value first. A take-back restores what was noted:

- **Key-level log (Tier K).** For each map below, the log keeps the prior
  value of each key the operation writes, the first time it writes it
  (`None` for a key the map did not hold). Writes go through the log's own
  methods (`insert`, `remove`, `get_mut`, `entry_or_default`, `retain`), which
  write through unchanged when no operation is logged.
  - Record maps: `accounts`, `demands`, `reservations`, `allocation_legs`,
    `transfers`, `consumptions`, `losses`, `fulfillments`, `outcomes`,
    `access_grants`.
  - Indexes: `reservation_by_demand`, `custodian_accounts` (whole sets per
    key), `dirty_demands` and `active_transfers` (membership per key),
    `demand_due_index` and `demand_expiry_index` (per instant: whether it was
    a key; per member: whether it was in the set; a set is never copied
    whole).
  - Candidate queues: `terminal_archive_candidates`,
    `terminal_archive_waiting`.
  - A loop that rewrites a whole map logs only what it removes
    (`retain`, `retain_nonempty`). It still scans the map, as before.
- **Whole-field copy (Tier F), at the operation's start.** Every other
  persisted field: the scalars (`format_version`, `state_revision`,
  `next_admitted_sequence`, `conservation`), `limits`, `continuation`,
  `identity_evidence`, `definitions`, `units`, `protected_floor_policies`,
  the report and observation maps, `report_cursor`, `run_budget`,
  `completion_leases`, `external_completion_participants`, the completion
  report maps, `archive_head`, `archive_retention_handles`,
  `archive_maintenance_receipts`, `hot_terminal`, `live`, `archive_horizon`.
  These are small, or grow with leases, holders and hot records, never with
  the open demands or the passes. The copy is taken from an exhaustive
  destructure of `ResourceState`, so a field added later does not compile
  until it is placed in a tier.
- **Not logged.**
  - The requester index (`settling.requesters`). A take-back restores it
    from each restored demand: the demand's id leaves the set of its current
    requester and returns to the set of its prior one. `install_demand` now
    puts the demand in the map before it notes it in the index, so that the
    log holds every demand the index does.
  - `partition_probes`, which every copy of a root shares on purpose, as
    before.
  - `settling.checks`, which no operation changes.

After a take-back the log stays active with no keys: the rejection that a
refused operation records is then logged like any other write, and the
`LimitExceeded` take-back of a rejection (`take_back_rejection`) is unchanged.

### Which path keeps the copy

The log runs only on the fast path. These keep the whole-root copy and the
copy-based byte count (`<CMD-1>`):

- the fallback (`OperationChecks::Named`);
- every other caller (`OperationChecks::Full`): the public
  `apply_operation`, the production output batch's own copy, fixtures;
- 0.32.0's path (`SettlePath::Old`), reachable from the unit tests only;
- the property test's comparison run (a test-only switch).

Out of scope (`<CMD-2>`): `settle_production_output_batch` still copies the
root once per batch, and `expire_selected_demands` once per sweep. Its
members settle on that copy, on the log when the copy is on the fast path.
`resource-settle-bench` prints what one such copy costs at each size
(`"root_copy"`, one `ResourceState::clone` of the live root after the
boundary), so that the next item is chosen on figures.

### The byte count without a copy

`encoded_root_bytes` now dispatches. On the fast path it writes a borrowed
view of the live root that `split_parts` would leave
(`crate::root_bytes`) through a counting writer:

- the same fields, in the same order, under the same names and
  `skip_serializing_if` rules;
- the attached hot terminal records left out of their maps
  (`Without`, `ReservationIndexView`), as `detach_hot_terminal` takes them
  out;
- `accounts`, `definitions`, `units` and `terminal_archive_candidates` as
  empty maps, `access_grants` and `custodian_accounts` skipped (empty), the
  run budget's partitions and the lease book's epochs as empty lists;
- the hot terminal ledger with each hot entry's encoded size added, and the
  live ledger with each live entry counted, the entries built from the
  attached records only, in split's order, with split's errors in split's
  order.

Every other path keeps the copy-based count
(`encoded_root_bytes_by_copy`). The fast path's limit check no longer calls
`encoded_root_bytes` (stage 2, below); the boundary's end validation still
does, once.

### The running byte count (stage 2)

The fast path's limit check (`check_operation_limits`) reads
`running_root_bytes`, a count kept from what was written, not from the whole
root (`crate::running_bytes`). It mirrors the view above, piece by piece:

- **Per entry:** each record map's entries (by key, the detached candidates
  left out), the reservation index (per demand, its detached reservations
  left out), the due and expiry indexes (per instant, per member), the
  sets, `terminal_archive_waiting`, the hot ledger's requester counts (per
  holder), the hot entries (per candidate sequence) and the live entries of
  `accounts`, `access_grants` and `custodian_accounts` (per key). A map's
  size is `2 + Σ entries + (n − 1)` commas, so a first entry, a last entry
  and a field skipped while empty come out of the same sum.
- **Per field (Tier F):** every other field keeps its encoded length, and
  is encoded again only when it differs from what was counted. The count
  keeps no copy of its own (item 1, CM Design's ruling): during an
  operation it compares each field with the copy the undo log took at the
  operation's start; when the operation ends, that copy becomes the count's
  basis, which it compares with between operations, and the next
  operation's log reuses it, copying again only the fields that changed
  since (or that were counted at another value). A whole other root put in
  place (a copy take-back, an expiry sweep's step back, an output batch
  that does not settle) makes every field unknown, to be encoded again. The
  three views that leave detached records out (the
  lease book's receipts, the participants' terminal grants, the maintenance
  receipts) are encoded again when their field changes or a detachment of
  their kind changes. `definitions`, `units` and the run budget's partitions
  (paired with their epochs, with split's epoch error) are summed as live
  ledger groups when they change.
- **The ledgers' own numbers:** the head's `hot_terminal` and `live` ledgers
  are written last, from the counted entries added to the ledgers' fields,
  so each number's decimal width is its own.

What changed is read from the log's own `touched` sets: every Tier K method
notes the key it writes while a count is kept, inside an operation or not,
and the hot ledger notes each requester whose count it changes. A take-back
restores the root and marks what it restored, so the count follows: a
take-back on the log first notes again every key the operation wrote (its
prior values), and every requester it noted, since a count inside the
operation (the limit check's) may already have taken them. Both are logged
whenever the operation is, with a count or without one: a count first built
inside the operation, at the boundary's first limit check, reads the whole
root after the operation's writes, so the take-back must note again what was
written before the count existed too (review r1, S1: requesters were logged
only while a count was kept, which left such a count too high). While a
whole-root copy is held (`OperationUndo::hold_copy`: the copy take-back, the
expiry sweep, the output batch's candidate), the keys each count takes are
kept, and noted again when the copy comes back; a count built from the whole
root while a copy is held is dropped when it comes back (G-145: before, a
count between a copy and its return, or inside an operation taken back on
the log, kept the values it had counted). The count is built from the whole
root at the first limit check of a boundary,
kept across the copy take-back, the output batch's copy (the log and count
move to the copy and back) and the expiry sweep's copy, and dropped by
`begin_boundary_settling`, any count error, the return of a copy held since
the count was built from the whole root, and the two whole-root refreshes
that bypass the log (`refresh_custodian_index`,
`refresh_hot_terminal_ledger`, fixture helpers that never run while the
plugin settles). A dropped count is rebuilt at the next call.

**Whole-root work.** A fast path that builds and retains one count
has three full counts across the boundary. It builds the running count,
validates the root and checks the count against a copy. A discarded count
can require an extra check and rebuild. A boundary without a running
count skips its comparison. Debug builds also check each operation.

**The comparison (`<CMD-4>`).** Once per boundary, after the end
validation (since 0.35.0 also without one, when the boundary changed
nothing), the plugin compares any retained running count with
`encoded_root_bytes_by_copy` (`compare_running_root_bytes`). A mismatch is an
error that ends the fast attempt: the boundary falls back to the copy path,
and the fallback diagnostic records it (`resource_settle_fallback_count`,
`resource_settle_fallbacks`, message "the running byte count (…) differs
from the encoded root's (…)"). A count dropped in the middle of the boundary
(a copy put back after the count was built from the whole root) is compared
the same way just before the drop, and a count error where the copy counts
is a difference too; the end of the boundary reports the first such
difference before its own comparison, with the same fallback (review r1,
N1). The bench and CI require zero fallbacks: `resource-settle-bench` warns
and fails after its report on any. Debug builds also assert the two counts
equal after every operation that settles on the fast path, and after every
take-back of the fault sweep.

**What the comparisons catch.** In every build, a drift that lasts until
the count (or the tally, below) is dropped or the boundary ends. A drift
that a later write to the same key corrects within the boundary heals before
either comparison and is not caught by them: catching it in a release build
would need the per-operation copy count (or read of every reservation) that
the running count and the tally exist to avoid. It is caught by the debug
builds' comparison after every operation of the fast path, and by the unit
tests' property test, which compares after every step on every seed,
release-route seeds included (CM Design, fix round 1).

### The reservation tally (G-145)

An allocation pass reads what the active reservations hold on each account
it draws from and how many are active. On the fast path it reads them from
`ReservedTally` (`crate::reserved_tally`), kept in `OperationUndo` beside
the running count, instead of from every reservation once a pass. It is
built with one read at the boundary's first allocation; the reservations'
`KeyLog` marks every key written since the tally last read (a second key set,
`marked`, beside `touched`), and each read counts the marked reservations
again (out first, then the active ones in, so an account's sum overflows
exactly when a read of every reservation would). A take-back on the log
marks the operation's keys again. `begin_boundary_settling` drops it; so do
the whole-root replacements that put another root back (`restore_whole`,
`abandon_candidate`) and a sync that fails; a clone has none. An adopted
output-batch candidate (`adopt_candidate`, `*self = candidate`) keeps it:
the candidate brings the moved log and its tally. Every drop site is listed
in "Where a count or a tally is dropped" below. The fallback and
`OperationChecks::Full` never build or read it.

Its checks: debug builds compare it with a read of every reservation at
every allocation pass, after every operation of the fast path, and after
every take-back of the fault sweep. Every build compares the two once per
boundary, beside `<CMD-4>`, and just before every drop in the middle of the
boundary: a whole-root replacement (`restore_whole`, `abandon_candidate`,
on the root the tally read), and a tally that fails where the read of every
reservation reads (review r1, N1). The end of the boundary reports a
difference found at a drop before its own comparison. A difference fails the
fast attempt ("G-145: the reservation tally differs: …") and is counted in
the plugin's host diagnostics as `canwu.resource.settle_tally_mismatch.v1`,
beside the fallback it causes (review r2, N1): the end compares
(`compare_at_boundary_end`) compare the tally even when the running count's
difference ends the attempt; an end compare whose own sync fails reports
the difference the sync kept, not its error; and a difference kept at a
drop when the attempt then fails for another reason, before the end
compares, is counted with the fallback (`settle_resource_lifecycle`). Each
difference is counted once.

**An attempt that fails before its end compares (G-147, 0.35.0).** An
operation's error or the end validation in `settle_lifecycle_on` can end the
attempt while it still holds a tally and a running count. The fallback drops
both with the attempt's root, so `compare_before_fallback` compares them
first. A tally difference is counted as above. A running count difference is
added to the fallback record's `fast_attempt`, after the error that ended the
attempt. The root may be half written at that point and need not encode, so
the two numbers are compared only when the split copy counts too. Nothing is
compared when the end of the boundary already did. In 0.34.0 neither was
compared nor counted there.

**A boundary that changes nothing (G-147, 0.35.0).** Its attempt returns
before the end validation, and in 0.34.0 also before the end compares, so a
tally or a count that differed was dropped uncounted, although it may be the
reason an operation was refused for room. Such a boundary now runs the same
end compares (`compare_at_attempt_end`). One that tried no operation (only
wakes, resends, or packets skipped before they settle) keeps neither, so only
its index is compared. An operation refused for archive or outcome room can
leave a tally, whose compare reads every reservation. One refused at the byte
cap leaves a count as well, whose compare copies and encodes the root once
more; that refusal already validated the whole root.

The byte-cap case is the costly one: both compares together take 1.22 ms at
512 demands and 4.25 ms at 2,048 (median of 31, release build, Windows
development machine, 2026-12-24), of a boundary that takes about 4.5 and
17 ms in all. CM Design accepted it with limits of its own, 1.5 and 5 ms,
because the case is rare and a wrong total that caused a refusal would
otherwise leave no trace. The limits of 0.48 and 2.0 ms stay for every other
boundary.

The diagnostic's name is exported as
`RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`, beside
`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC` (additive, CM Design, fix round 1);
count it with `PluginHostDiagnostics::count(PLUGIN_NAME, …)`.
`resource-settle-bench` prints the count beside the fallbacks
(`"tally_mismatches"`) and fails on any. What the comparisons catch, and
what only the per-step checks catch, is as for the running count above.

The allocation's remainder of the requester's open demands is summed over
G-142's requester index on the fast path only, with a debug comparison
against the read of every demand. The fallback (`Named`) and `Full` read
every demand for it, as 0.33.0 did (CM Design, fix round 1), so a fault of
the index cannot reach the fallback's remainder. In 0.34.0 `Named` still read
the index to choose its candidates, as in 0.33.0; G-146 ended that.

**The requester index is checked, and the fallback reads none (G-146,
0.35.0, CM Design's ruling).** The fast path chooses an allocation's
candidates from the index, and up to 0.34.0 only debug builds compared it
with the demands, while the fallback read an index too: a fault of the index
in a release build would have settled the wrong demands, with nothing
recorded. Now:

- Only the fast attempt builds and reads the index
  (`begin_boundary_settling`, `indexed_requester_demands`). The fallback
  scans the demands.
- Every build compares the index with the demands once per boundary
  (`compare_requester_index`): after the boundary's last read of it, whether
  or not the root changed, or in `compare_before_fallback` when the attempt
  failed earlier. Every indexed id must be a demand of the requester it is
  under, and there must be as many ids as demands. That is one lookup a
  demand, and no second index.
- A difference is counted once as
  `canwu.resource.settle_index_mismatch.v1`
  (`RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC`), and falls back. A tally that
  is wrong as well is still counted, before the fallback.
- **Limit:** a difference that is gone before the compare isn't caught, even
  when a pass read the index in between: a later write of the same boundary
  corrected it, or the demand it concerned left the root (a cancel, an
  expiry, an operation taken back). Only the debug builds' compare at every
  read catches it.
- Cost gate: at most 1 % of the accepted boundary, 0.48 ms at 512 demands and
  2.0 ms at 2,048. Met: 0.13 ms at 512 (worst 0.15) and 0.56 ms at 2,048
  (worst 0.67), the median of 31 samples with a cold cache on the Windows
  development PC (2026-12-24). `the_index_compare_costs` in
  `settle_tests.rs`, a release-mode measurement run by hand, prints it.

### Where a count or a tally is dropped

The complete list of the sites that drop the running count (C) or the tally
(T), from review r2's search of every `untrack()`, `drop_tally()`,
`running.take()`, `tally.take()`, `*self =`, and `mem::take` or
`mem::replace` of `undo` or of a work's state. Lines are those of the 0.34.0
candidate; paths are under `crates/extensions/canwu-resource/src/`.

| id | what drops | site | reached from | mid-boundary on the plugin's path | compared first |
|---|---|---|---|---|---|
| T1 | tally | `undo.rs:960` (`whole_root_replaced` → `drop_tally`) | `restore_whole` (`undo.rs:1351`): the copy take-back (`undo.rs:1340`; on the fast path under a test switch only, copy held at `runtime.rs:3201`), and the expiry sweep's step-backs (`runtime.rs:8931`, `8954`; copy held at `8903`) | yes | yes, on the root being replaced (`undo.rs:1356` → `compare_before_drop`, `undo.rs:1373`) |
| T2 | tally | as T1 | `abandon_candidate` (`runtime.rs:2942`) | yes | yes, on the candidate (`runtime.rs:2943`) |
| T3 | tally | `reserved_tally.rs:220` (a sync that fails) | `allocate` (`runtime.rs:4540`) and every compare | yes | yes: a read of every reservation; a difference only where the read succeeds |
| T4 | tally | `settle.rs:292` | `begin_boundary_settling` (`plugin.rs:3257`) | no: the boundary's start, which also clears the kept differences | not needed |
| T5 | tally | a clone has none (`undo.rs:1237`) | forks, decoded roots, debug shadows, sweep probes | no; the one clone put in the root's place mid-boundary is the adopted candidate (`runtime.rs:2934`), which brings the moved log and tally | not needed |
| T6 | tally | `settle_resource_lifecycle` (`plugin.rs`): the failed fast attempt's root is dropped whole (added in 0.35.0, G-147) | any error of the fast attempt | the attempt ends here | yes (`compare_before_fallback`, `undo.rs`), unless the end compares ran |
| T7 | tally | `settle_lifecycle_on` (`plugin.rs`): a boundary that changed nothing returns, and its work is dropped (added in 0.35.0, G-147) | the unchanged return | the attempt ends here | yes, by the end compares (`compare_at_attempt_end`, `plugin.rs`) |
| C1 | count | `undo.rs:955` (`whole_root_replaced` → `untrack`), when counted from the whole root since the copy (`drops_count_when_replaced`, `undo.rs:965`) | as T1 and T2 | yes | yes (`undo.rs:1381`) |
| C2 | count | `running_bytes.rs:1442` onward: a failed count does not put `running` back | the limit check (`runtime.rs:9763`), the end compare (`running_bytes.rs:1490`), `compare_before_drop` | yes | yes: a copy count (`running_bytes.rs:1470`); a difference only where the copy counts |
| C3 | count | `settle.rs:291` | `begin_boundary_settling` | no | not needed |
| C4 | count | `root.rs:1351` (`refresh_custodian_index`), `root.rs:1370` (`refresh_hot_terminal_ledger`) | public fixture helpers; the crate's only caller is `into_records` (`root.rs:2057`) | no: off the plugin's settle path | no |
| C5 | count | a clone has none | as T5 | no | not needed |
| C6 | count | as T6 (added in 0.35.0, G-147) | as T6 | the attempt ends here | yes, where the copy counts too, unless the end compares ran |
| C7 | count | as T7 (added in 0.35.0, G-147) | as T7 | the attempt ends here | yes, by the end compares |

Not drops: `begin_operation_log` takes the count and puts it back; a sync
that succeeds puts the tally back; `rollback_operation_log` and
`restore_whole` put the log back; `persist`'s `mem::replace` (`root.rs`)
runs after the end compares. A compare where both sides fail (the tally's
sync and the read, or the count and the copy) records no difference
(review r2, nit 1).

## The log is never state

- Not serialized (`#[serde(skip)]`), not hashed, and equal to any other log
  (`PartialEq` is always true), so root equality, encodings and hashes do not
  see it.
- A clone of a root has an empty, inactive log (`Clone` gives the default).
  A fork, a decoded root, a restored root, and an assembled root
  (`graft_live_root` destructures the field and drops it) all start empty.
- Outside an operation the log is inactive and its methods write through:
  host calls to public methods get today's results.

## What does not change

- **Formats:** resource state format 10, bucket formats 2 and 3, snapshot,
  continuation, paged checkpoint, journal. No persisted field was added or
  changed; the new field is `#[serde(skip)]`.
- **Semantic hash:** unchanged; the log is not encoded.
- **Recorded results:** outcomes, skips, deferrals, events, digests, record
  bytes and every `NoRoom` decision are the same. A take-back on the log
  restores the root the copy restored (checked in debug builds after every
  take-back), and the counted byte number is the copy-based one (checked in
  debug builds after every count).
- **Public API:** no public signature or type changed, including the types
  of `ResourceState`'s public fields. G-142's contracts (the fallback and its
  diagnostics) are unchanged; since 0.35.0 its requester index is compared in
  every build and the fallback keeps none (G-146). Two public items are
  added, both constants: `RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC` (0.34.0;
  CM Design, fix round 1) and `RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC`
  (0.35.0).

## Safety checks

- **Debug shadow** (`cfg(debug_assertions)`, `runtime.rs`,
  `settle_operation_measured`): on the log, a copy of the root is kept at the
  operation's start. After every take-back on the log, on each of the three
  routes, the restored root must equal it by canonical bytes, by equality and
  by its requester index (and, in unit tests, by the requesters the index
  forgot) (`undo::assert_restored`).
- **End-point check** (debug builds): after every operation that settles on
  the log, the log is applied to a copy of the result, which must give the
  shadow back (`ResourceState::assert_log_covers`). A write the log missed,
  anywhere, fails the suite that made it. This runs for every operation of
  every debug suite on the fast path, so every operation kind a suite reaches
  is checked: batch members, output batch members, consumption batches,
  completion steps, budget revisions and expiry ticks included.
- **Fault sweep** (unit tests, `undo::sweep`): with the sweep on, each
  operation on the fast path is first settled on copies of its root that are
  taken back before its k-th logged write, k = 0, 1, … until it settles with
  fewer writes, then once by a forced room shortage and once by a forced
  `NoRoom(RootLimit)` at its end. Each copy must equal the root it started
  from.
- **Write sites:** every write to a Tier K map goes through the log, except
  the sites below, which never run inside an operation. Each asserts in
  debug builds that no operation is logged
  (`debug_assert!(!….undo.is_active())`); the end-point check would also
  catch one that did.
  - `refresh_custodian_index` (`root.rs`): a public helper for fixtures and
    `into_records`. It also drops the running count.
  - `refresh_hot_terminal_ledger` (`root.rs`): rebuilds the hot ledger. It
    also drops the running count.
  - `split_parts` (`root.rs`): consumes a copy (one `clear`, three
    `std::mem::take`).
  - `ResourceRootWork`'s seal (`root.rs`): empties the candidate map between
    packets, now through the log's `remove`, so a running count follows.
  - `ResourceRootWork`'s persist (`root.rs`): `mem::replace` of the whole
    root.
  - `graft_live_root` (`root.rs`): the assignments that assemble a whole
    root (on `whole` and on the new root).
  - Whole-root assignments in `runtime.rs`: the output batch's
    `*self = candidate`, the expiry sweep's restores (`restore_whole`, which
    keeps the log and its running count), and the copy take-back (also
    `restore_whole`).

  No compile-time guard is possible while the fields stay `pub BTreeMap`.

## Risks

- **A missed write in a release build** restores a wrong root. The end-point
  check makes any missed write on a path a debug suite runs fail; a path no
  suite runs is not covered.
- **Tier F at the start** copies the small fields on every operation on the
  fast path, writes or not. That cost is of the same order as what each
  operation already pays for them (`refresh_continuation` reads the lease
  books and observation heads; every applied operation marks every report
  grant dirty).
- **Debug builds are slower:** on the fast path each operation now also
  copies the root twice (the shadow and the end-point check) and computes the
  byte count twice. Release builds do none of this.
- **The byte count view must track the state's serde layout.** The view
  destructures `ResourceState`, the run budget and both books, so a new field
  does not compile until it is placed; a changed attribute is caught by the
  debug equality assertion.
- **The running count can drift** if a write bypasses the log's methods.
  The boundary's comparison then falls back, which settles the boundary
  right but slowly, and the diagnostics count it. Debug suites fail on the
  operation that drifted.
- **One per-operation cost:** each operation compares the Tier F fields
  twice, at its start (with the basis) and at its limit check (with its
  start copy). The profile measured neither the hot-ledger copy nor the
  comparison as growing materially with N (G-144 hand-back, "Profile").

## Tests

In `crates/extensions/canwu-resource/src/settle_tests.rs`:

- The G-142 differential tests stay. Their counters now also count
  take-backs on the log by route and on the copy. The old path and the
  forced fallback must take nothing back on the log; the main scenario's fast
  path must take its rejections back on the log.
- `the_undo_log_takes_an_applied_operation_back_on_each_route_as_the_copy_does`:
  an accepted pass refused for room behind four rejections fills the hot
  outcome budget (the room route), and an applied pass the byte cap refuses
  (the limit route). The old path, the fast path and the forced fallback must
  be byte-identical, and the fast path must take each back on the log.
- `the_undo_log_restores_the_root_at_every_write_of_every_operation_of_the_runs`:
  the fault sweep over the G-142 scenarios and the two above (allocations
  accepted and rejected, resends, taken keys, cancels, demand expiries,
  completion leases, transfers, archive commits around them).
- `the_undo_log_restores_the_root_at_every_write_of_each_operation_kind`:
  the fault sweep over lease and participant expiry ticks, account
  creation (applied and refused), demand submission, amendment, allocation
  (applied and stale) and cancel, and two run budget revisions, on a whole
  root on the fast path's checks.
- `random_runs_settle_the_same_on_the_undo_log_as_on_the_copy`: the property
  test. Eight seeds (144, 1144, 2144, 3144, 4144, 5144, 7144 and 44144)
  each exercise six boundaries. Each boundary draws up to five ordinary
  packets, including accepted and stale passes, retries, cancels and
  archive commits. A separate random stream can add a burst of stale
  passes that exceeds the remaining hot outcome budget. When both budgets
  apply, it can also add byte headroom so a burst can reach the room check.
  Each seed runs on the log and the copy. Receipts, head and state hashes,
  root encodings, outcomes, skips and events must match byte for byte.
  At least one run must exercise both room and limit take-backs alongside
  the apply and copy routes. A failed comparison prints the
  seed and the sequence. The generator is SplitMix64,
  `canwu_core::DeterministicRng`'s algorithm, copied because this crate does
  not depend on `canwu-core`. A longer variant (32 seeds, twelve boundaries)
  is `#[ignore]`.
- The fault sweeps count forced take-backs per route; each sweep test
  requires the room route and the limit route each to have been taken. The
  operation-kind sweep validates the root and checks the running count after
  every step, whatever its result.
- `a_clone_or_decoded_root_has_no_undo_log`.
- `the_counted_root_size_is_the_split_copys`: five roots (the leased root, an
  empty root, a root with an archive horizon, a root with waiting records and
  batch members, a run budget with two partitions under one epoch key), each
  counted every way: by copy, counted, and running.
- Stage 2, one test per trap, each on a running count that must be built
  from the whole root only once:
  - `the_running_count_follows_fields_and_entries_that_appear_and_go`: a
    skipped map's first and last entries, a set emptied and refilled, index
    instants and members coming and going, a `None` field, every demand
    leaving.
  - `the_running_count_counts_custom_encodings_and_keys_that_are_not_strings`:
    `holder_counts` through hot candidates, `custodian_account_sets`, `u64`
    keys up to `u64::MAX`, `SimTime` keys.
  - `the_running_count_counts_the_ledgers_numbers_at_their_width`: the hot
    and live ledgers' numbers across a power of ten.
  - `the_running_count_encodes_a_whole_field_again_when_it_changes`: Tier F
    fields, batch members, definitions, units, partitions.
  - `a_take_back_restores_the_running_count_with_the_root`: on the log and by
    the copy.
  - `a_take_back_on_the_log_restores_a_count_first_built_inside_the_operation`
    (review r1, S1): no count when the operation starts, a requester's hot
    terminal count changed, the limit check's first count, a take-back on
    the log.
  - `the_stale_count_bug_a_take_back_on_the_log_after_the_limit_checks_count`
    and `the_stale_count_bug_a_whole_root_copy_put_back_after_a_count`
    (CM Design, fix round 1): one per case of the stale-count bug G-145's
    build found, each failing on the code before its fix. The second puts a
    copy back each way one comes back: `restore_whole`, an output batch's
    candidate detached and abandoned or adopted, and a count first built
    while the copy was held (dropped).
  - `the_running_count_follows_whole_fields_through_operations_and_between_them`
    (item 1): whole fields written in an operation, between operations,
    written back within one, taken back on the log and by a copy.
  - `a_root_exactly_on_the_cap_settles_and_one_byte_over_is_refused_on_every_path`:
    a cap whose operation room is exactly the third pass's root size, and one
    byte less, on the old path, the fast path and the forced fallback.
  - `a_running_count_one_byte_off_falls_back_and_is_recorded`: a test-only
    switch shifts the count by one byte; each boundary that kept a count
    falls back, records the mismatch, and settles as the old path does.
  - `a_boundary_counts_the_whole_root_a_fixed_number_of_times`: two passes
    and eight passes build the count from the whole root equally often.
- G-145, the reservation tally:
  - `the_reservation_tally_follows_random_operations_forks_saves_batches_and_copies`:
    CM Design's property test. Twelve fixed seeds (145000 to 145011) of 24
    steps on the leased root: operations (up to three passes, stale passes,
    cancels and passes taken back by a forced room shortage or
    `NoRoom(RootLimit)`), a fork (a clone), a save and restore mid-boundary
    (encoded, decoded, its settlement begun again), an output batch's
    candidate taken in the root's place or abandoned, a whole-root copy put
    back, and new boundaries. After every step the tally must equal a read of
    every reservation and the running count, when one is kept, the split
    copy's; a step may leave no count, so that an operation's limit check
    builds it (review r1, S1). Right after every whole-root replacement the
    tally must be gone, and no drop may have found a difference (nit 1, N1).
    A third of the seeds take a release build's route, a third run with the
    fault sweep.
    `CANWU_G145_TALLY_SEED` runs one seed; a longer variant (128 seeds of 64
    steps) is `#[ignore]`.
  - `the_reservation_tally_finds_a_missed_note_at_its_step_and_a_later_write_corrects_it`
    (CM Design, fix round 1): the missed-note shape. Six seeds (145100 to
    145105), two on each route, of the property test above; on each, from a
    step its seed picks, one write to an active reservation misses its note
    through a test-only fault hook (`switch::with_missed_note`: neither
    marked for the tally nor touched for the count). The step's comparisons
    must find both drifts, through the property test's own per-step checks
    (`assert_tally`, then the count's), each caught as a panic at that step
    (review r2, nit 4); a later write to the same reservation must
    correct them, after which the end-of-boundary comparisons alone pass,
    which is why the per-step checks exist.
  - `the_reservation_tally_is_never_state_and_the_slow_path_never_reads_it`:
    the encoding, a canonical digest and equality are the same with the tally
    built and without it, and an allocation under `Named` and under `Full`
    settles the same with a spoiled tally, an empty requester index and a
    poisoned index remainder (`switch::with_requester_index_poisoned`) as
    without them.
  - `a_reservation_tally_that_differs_falls_back_and_is_counted`: a test-only
    switch makes the per-boundary comparison of a tally still kept differ;
    each boundary that kept a tally falls back, the mismatches are counted
    beside the fallbacks, and the run settles as the old path does. It says
    nothing about a tally dropped earlier, which the next test covers.
  - `a_tally_or_count_dropped_with_a_stale_value_fails_the_boundary_end`
    (review r1, N1): a stale tally on an abandoned candidate, and a stale
    tally and count put back with a copy, are each reported at the
    boundary's end, after a tally and a count built again agree. With both
    kept, the count's difference ends the attempt and the tally's is still
    handed over, once (review r2, N1 (a)).
  - `a_count_difference_that_ends_the_attempt_still_counts_the_tally_difference`
    (CM Design, fix round 2): through the plugin, one boundary in which the
    count's difference ends the attempt while the tally differs too; each
    counter, `settle_fallback.v1` and `settle_tally_mismatch.v1`, reads
    exactly 1.
  - `a_tally_that_overflows_where_the_reservations_read_is_a_difference`
    (T3, and review r2's N1 (b)): a test-only hook fills one account's
    tally to `u64::MAX`; the sync that overflows keeps a difference and
    drops the tally, and an end compare whose own sync overflows reports the
    difference, not the overflow.
  - `a_count_that_fails_where_the_copy_counts_is_a_difference` (C2): a
    test-only hook fails one count; the count is dropped, the difference
    kept, and the end compares report it.
  - The differential tests require zero tally mismatches beside zero
    fallbacks.
- G-147 (0.35.0):
  - `a_wrong_tally_is_counted_when_the_attempt_fails_for_another_reason`: a
    broken invariant fails the attempt while its tally is wrong, once with a
    right running count and once with a wrong one. The tally counter reads
    exactly 1, and the fallback record names the count, after the invariant,
    only when it is wrong.
  - `an_attempt_that_fails_in_the_middle_of_an_operation_reports_no_difference`:
    an operation stopped before its outcome is recorded (the root does not
    encode) and right after (it does, and the count is compared), with a
    right tally and a right count.
  - `a_wrong_tally_the_boundary_end_reported_is_not_counted_again_at_the_fallback`:
    each difference is reported once, a difference kept at an earlier drop
    included, and the next boundary compares again.
- G-146 (0.35.0):
  - `a_requester_index_that_misses_a_demand_falls_back_and_is_counted`: with
    one demand missing, a pass would settle other demands. The boundary
    counts one mismatch, falls back once, and leaves the old path's bytes.
  - `a_wrong_index_is_counted_once_whatever_ends_the_attempt`: once when an
    operation ends the attempt first, and once beside a wrong tally.
  - `an_index_entry_that_no_demand_of_its_requester_backs_is_a_difference`:
    an unknown demand, and one listed under another requester.
  - `the_index_compare_costs` (`#[ignore]`): prints the compare's cost in a
    release build, and beside it the cost of the end compares of a boundary
    that kept a tally and a count (G-147).
- `a_boundary_that_changes_nothing_still_compares_its_index_tally_and_count`
  (G-146, G-147): one pass the byte cap refuses, with a wrong index and with a
  wrong tally, each of which counts one mismatch and one fallback, and with a
  wrong count, which falls back once and is named in the record. The skip is
  the old path's.
