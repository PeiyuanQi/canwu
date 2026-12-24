# Versioning and Persistence

Canwu is pre-1.0. Format 8 is a deliberate clean break: the 0.13 runtime
writes and reads only its current contracts. There is no implicit loader or
runtime migration for pre-8 data. Applications that need old
records must keep the old engine or run an explicit, application-owned export
outside the Canwu runtime.

## Current contract

The workspace version is `0.35.0`. A live `SimulationSnapshot` has:

- snapshot format `9`;
- commitment format `9`;
- checkpoint/evidence-journal format `6`;
- paged-checkpoint envelope format `7` and continuation checkpoint format `5`;
- state revision format `3`;
- admission cursor format `3`;
- exact replay revision format `3`;
- a declared `RunManifest`, a declared or `CompatibilityV1` run
  configuration, and canonical `initial_scenario`;
- a non-zero `authority_root_seed`, derived independently from the simulation
  random streams.

Typed loading and strict JSON loading reject any other engine or contract
version. Strict JSON loading also rejects unknown fields at every nested
object and rejects a wire value whose canonical re-encoding changes shape.

Version 0.35.0 is a pre-1.0 minor release with five packages, each described
below under its own lead.
Two are in `canwu-resource` and close the two limits 0.34.0 left on the
checks of the resource lifecycle settle. Every build now compares the
requester index with the demands once per boundary, the fallback no longer
reads that index, and a difference is counted under a new plugin host
diagnostic (downstream gap G-146).
And a fast attempt that ends before the end of its boundary compares, because
it failed or because the boundary changed nothing, now compares its
reservation tally and its running byte count before they are dropped
(downstream gap G-147).
The third lets a movement capacity pool leave the runtime after its window,
so a run is no longer limited to 256 pools over its whole life
(`canwu-movement`: downstream gap G-149).
The fourth is about the time a large continuation checkpoint takes to restore
(downstream gap G-148). A measuring aid, behind a cargo feature that
applications leave off, names each stage of a restore as the stage ends. A host
can stop a running restore through a new function, which then returns a new
error code. And every continuation restore does less repeated work: it reads
its JSON without a value tree, copies less, and hashes less.
The fifth frees the completion lease of a production execution that is
cancelled while it runs, which 0.34.0 kept for good, and lets the production
archive take an ended execution or facility project that a later operation
names (`canwu-production`: downstream gap G-164).
No format number moves in any of the five packages. Only `canwu-movement`
(G-149) and `canwu-production` (G-164) move their semantic hashes. As with any
version change, the engine version in every checkpoint hash changes,
first-party plugins that take their plugin version from the crate version
report a new one, and the exact engine-version check rejects 0.34.0 saves.
G-146, G-147, and G-164 break no build against the supported API. G-149 adds
one public field to `MovementState`. G-148 adds one function, one method, and
one error code beside what exists and changes no signature (see "The
source-incompatible changes" below). One refusal of a continuation restore
changes its error (see "A changed refusal" under G-148). So pin `=0.35.0` and
write fresh saves; nothing written by 0.34.0 loads.

Four packages have a proposal under `docs/proposals`. The proposal, this entry,
and the rustdoc of the changed items are the contract. G-164 has no proposal:
its contract is this entry, the README of `canwu-production`, and the rustdoc
of `PRODUCTION_SEMANTIC_HASH`.

- The requester index is checked in every build, and the fallback reads none
  (`canwu-resource`: downstream gap G-146; the paragraph "The requester index
  is checked, and the fallback reads none" of
  `resource-operation-undo-log.md`).
- A fast attempt compares before its tally and count are dropped
  (`canwu-resource`: downstream gap G-147; the paragraphs "An attempt that
  fails before its end compares" and "A boundary that changes nothing" of
  `resource-operation-undo-log.md`).
- Movement capacity pools retire (`canwu-movement`: downstream gap G-149;
  `movement-pool-retirement.md`).
- Checkpoint restore (`canwu-sim`, `canwu-api`, `canwu-fiscal`, and the
  performance harness: downstream gap G-148; `checkpoint-restore-cancel.md`).
- A cancelled execution gives back its lease (`canwu-production`: downstream
  gap G-164; no proposal).

Formats and hashes. No format number moves. G-149 changes the `canwu-movement`
row and G-164 the `canwu-production` row. G-148 changes the `ErrorCode` row and
the cargo feature row. Each row says why:

| Item | 0.34.0 | 0.35.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation checkpoint formats | 9, 9, 6, 7, 5 | 9, 9, 6, 7, 5 | the engine version in every checkpoint hash changes, as with any version change; G-148 changes how a continuation checkpoint is read and checked, and nothing that is written |
| Plugin descriptor (every plugin) | — | — | unchanged: no plugin registers a new system, schema, stream, ingress, or event; a plugin host diagnostic is not part of a descriptor |
| `canwu-resource` plugin | version `0.34.0` (the crate version); `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b80…f725` | version `0.35.0`; `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b802c143b0c9e200a50039259cdc7b02f9a6ff3759a4404b56d9836f725` | no format number moves and the hash line is unchanged: the requester index is never persisted, hashed, or compared with another root's, and an index that equals the demands gives the fallback's scan the same candidates the index gave (G-146); the compares read and never write, and change no result (G-147) |
| `canwu-production` plugin | version `0.34.0` (the crate version); `PRODUCTION_SEMANTIC_HASH` `3aee66c4…570d` | version `0.35.0`; `PRODUCTION_SEMANTIC_HASH` `d1f9ea1d580dcd5e774f053cdcab1aca1a760e47cd1738adcdccfaaf21919897` | a cancelled running execution completes its resource participant, and the archive takes an ended execution or facility project that a later operation names (G-164); no record, packet, or format number changes; the manifest moves its `canwu-resource` pin with the version |
| `canwu-economy-reference` and `canwu-force-supply-reference` plugins | version `0.34.0` (the crate version); `ECONOMY_SEMANTIC_HASH` `c1b679b5…e508`; `FORCE_SUPPLY_SEMANTIC_HASH` `f0173595…8b31` | version `0.35.0`; both hashes unchanged | no code of these crates changes |
| `canwu-movement` plugin | version `0.34.0` (the crate version); `MOVEMENT_SEMANTIC_HASH` `e9a010db…18b8` | version `0.35.0`; `MOVEMENT_SEMANTIC_HASH` `7515760763bd6c01b93912c26e54ca418ef5fa0467dd9716d0ed462e8a287ba0` | a pool retires after its window; the new record field `retired_pools` is left out while empty, so no format number moves (G-149) |
| Resource archive blob format, and the lookup page and filter page encodings | blob format 1 | blob format 1 | unchanged |
| `ResourceError` | — | — | no new variant |
| `canwu-fiscal` plugin | version `0.8.0-experimental` (fixed) | version and semantic hash unchanged | its activation check reads the cancel flag and compares each record as it builds it (G-148); it reaches the same answers with the same messages |
| `ErrorCode` | — | new variant `RestoreCancelled` (`restore_cancelled`) | returned by a cancelled restore, and by `PluginActivationContext::check_cancelled` inside one (G-148); `ErrorCode` is `#[non_exhaustive]`, so the variant breaks no build |
| Cargo features of `canwu-sim` and `canwu-api` | no `restore-stages` | new feature `restore-stages`, off by default | a measuring aid for the performance harness, outside the supported API (G-148); applications never enable it |

Plugin semantic hashes. No hash line changes for G-146, G-147, or G-148, so the
0.32.0 values of `RESOURCE_SEMANTIC_HASH`, `ECONOMY_SEMANTIC_HASH`, and
`FORCE_SUPPLY_SEMANTIC_HASH` stand. A host moves two semantic-hash pins: that
of `canwu-movement` (G-149) and that of `canwu-production` (G-164). A semantic
hash moves when handler behaviour changes. The requester index is a working
copy of the demands' requesters, built for one boundary and never state. On
every state whose index equals its demands, which is every state a correct
engine reaches, the fallback's scan chooses the candidates the index chose, and
the unit tests compare the fast path with the per-operation path byte for byte.
The compares themselves read and never write. `canwu-fiscal`'s activation check
reaches the same answers with the same messages (G-148), so its hash stays too.

Plugin versions. A plugin whose version is its crate version reports `0.35.0`:
`canwu-correspondence`, `canwu-culture` (both plugins),
`canwu-history-research`, `canwu-information`, `canwu-law`, `canwu-movement`,
`canwu-production`, `canwu-resource`, `canwu-society`, `canwu-technology`,
`canwu-economy-reference` (the plugin and its evidence plugin), and
`canwu-force-supply-reference`. The fixed versions do not move: `canwu-fiscal`
`0.8.0-experimental`, `canwu-military` `0.31.0`, the Ming fiscal adapter `2`,
and the reference world `1`. So every checkpoint hash of a run that registers
a crate-versioned plugin changes, as at every release.

**The requester index is checked in every build, and the fallback reads none
(`canwu-resource`: downstream gap G-146).** The fast path chooses an
allocation's candidates from the requester index that 0.33.0 builds for the
boundary. Up to 0.34.0 only debug builds compared that index with the
demands, and the fallback read an index too. So a fault of the index in a
release build would have settled the wrong demands on both paths, with
nothing recorded.

- **The fallback scans.** Only the fast attempt builds and reads the index.
  The fallback (the per-operation path), the public
  `ResourceState::apply_operation`, and every other caller off the fast path
  read the demands themselves, for their candidates as for the remainder, so
  a fault of the index cannot reach them. A state that holds an index is
  still scanned on every path but the fast attempt's.
- **The compare, in every build.** Once per boundary the plugin compares the
  index with the demands: after the boundary's last read of it, whether or
  not the root changed, or just before the fallback when the attempt failed
  earlier. Every indexed id must be a demand of the requester it is under,
  and there must be as many ids as demands. A demand has one requester, so
  that is one lookup a demand, and no second index is built.
- **A difference falls back and is counted.** A difference ends the fast
  attempt ("G-146: the requester index holds … of … demands and misses demand
  `…`", or "G-146: the requester index lists demand `…` under a requester
  whose demand the root does not hold"). The boundary settles again on the
  per-operation path, which reads no index, and that result is the
  boundary's. A tally that is wrong in the same attempt is still counted,
  before the fallback.
- **The diagnostic, the release's public addition in `canwu-resource`.**
  `RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC` is the name
  `canwu.resource.settle_index_mismatch.v1`, exported beside
  `RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`. Its rustdoc is the contract,
  quoted here in full (links shown as code):

  > The name of the plugin host diagnostic a fast attempt leaves when its
  > requester index differs from the root's demands (G-146), beside the
  > fallback (`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`) the same attempt then
  > takes, which reads no index: a JSON object of the boundary id, its time,
  > and the difference. A quiet run has none; any one is a stop for review.
  > Count them as `RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC` says.
  >
  > **What it catches.** The fast path chooses an allocation's candidates
  > from the index. Every build compares the index with the demands once per
  > boundary: after the boundary's last read of it, or, when the attempt
  > failed before that, just before the fallback. A difference that lasts
  > until then is counted under this name, once. One that is gone by then is
  > not, even when a pass read the index in between: a later write corrected
  > it, or the demand it concerned left the root (a cancel, an expiry, an
  > operation taken back). The debug builds' compare at every read catches
  > that one.

  The count is the run's own, like the fallback count and the tally mismatch
  count: it is not saved, a new, restored, or forked run starts at 0, and it
  is exact while `uncounted()` is 0.
- **Unchanged.** Authoritative state, every persisted format, the semantic
  hash, and, on every state whose index equals its demands, the recorded
  results. What changes is the outcome of an engine fault: where 0.34.0's
  release build could commit a boundary settled from a wrong index, 0.35.0
  counts the difference and commits the per-operation result.
- **Tests.** `a_requester_index_that_misses_a_demand_falls_back_and_is_counted`
  takes the route a release build takes with one demand missing from the
  index: one index mismatch, one fallback, and the same bytes as the
  per-operation path. `a_wrong_index_is_counted_once_whatever_ends_the_attempt`,
  `an_index_entry_that_no_demand_of_its_requester_backs_is_a_difference`, and
  `a_boundary_that_changes_nothing_still_compares_its_index_tally_and_count`
  cover the other cases.
- **Measured cost of the compare.** CM Design's exit is at most 1 % of
  0.34.0's accepted boundary: 0.48 ms at 512 demands and 2.0 ms at 2,048. In
  a release build on the Windows development machine (2026-12-24), each
  sample with a cold cache, the median of 31 samples was 0.15 ms at 512
  demands (worst 0.19) and 0.52 ms at 2,048 (worst 0.66).
  `the_index_compare_costs`, an ignored test that prints and asserts nothing
  about time, measures it.
- **Measured settlement time per boundary.** The exact `v0.34.0` tag against
  0.35.0, with G-146 and G-147 in it, on the Windows development machine
  (2026-12-24, 13:16 to 13:22 UTC; release builds, nothing else busy). Medians
  of 15 samples each, five rounds of three, old and new in turn:

  | Passes in one boundary | Accepted, 0.34.0 | Accepted, 0.35.0 | Rejected, 0.34.0 | Rejected, 0.35.0 |
  | ---: | ---: | ---: | ---: | ---: |
  | 256 | 24.0 ms | 23.8 ms (-0.9 %) | 13.1 ms | 13.3 ms (+1.3 %) |
  | 512 | 48.2 ms | 48.4 ms (+0.4 %) | 26.1 ms | 26.5 ms (+1.3 %) |
  | 2,048 | 199.0 ms | 202.7 ms (+1.9 %) | 103.9 ms | 104.1 ms (+0.3 %) |

  CM Design's limit for accepted passes is "no slower". It passes under CM
  Design's rule that rounds which overlap count as noise: the five rounds at
  2,048 gave +5.4, +2.8, +1.1, -0.8 and -3.0 %. The limit for rejected passes
  is about 10 %. No sample of 0.35.0 had a fallback or a tally mismatch, as the
  exit requires. The bench has no index mismatch count of its own, but every
  index mismatch also falls back, so there was none.
- **New API, `canwu-resource`.** `RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC`.

**A fast attempt compares before its tally and count are dropped
(`canwu-resource`: downstream gap G-147).** In 0.34.0 two kinds of fast
attempt dropped a reservation tally and a running byte count without
comparing them. One failed before the end of its boundary compared anything,
on an operation's error or on the end validation, and the fallback dropped
both with the attempt's root. The other settled a boundary that changed
nothing, and returned before the end compares. A tally that had gone wrong
in either left no trace of its own.

- **A failed attempt compares before the fallback.** Before the fallback
  settles the boundary again, the failed attempt's tally and running count
  are compared while the root they read is still at hand, whatever ended the
  attempt.
- **A boundary that changes nothing compares too.** Its attempt now runs the
  same end compares before its work is dropped. Such a tally or count may be
  the reason an operation was refused for room. A boundary that settled no
  operation keeps neither, and compares nothing.
- **What that costs.** Only a boundary that changes nothing because the byte
  cap refused an operation pays for both compares: a median of 1.22 ms at 512
  demands and 4.25 ms at 2,048 (31 samples, release build, Windows
  development machine, 2026-12-24), of about 4.5 and 17 ms for the whole
  boundary. CM Design's limits for this case are 1.5 and 5 ms.
- **A tally difference is counted** under
  `canwu.resource.settle_tally_mismatch.v1`, once, beside the fallback.
- **A running count difference of a failed attempt is named in the fallback's
  record.** It is added to `ResourceSettleFallback::fast_attempt` after the
  error that ended the attempt, separated by "; ": "…; G-144: the running
  byte count (…) differs from the encoded root's (…), when the fast attempt
  failed". It has no counter of its own (CM Design's ruling); the fallback
  count covers it.
- **A half-written root.** An operation that failed may have left the root
  half written. The tally is compared with a read of the same reservations
  either way. The running count is compared only when the root still encodes,
  since a half-written root need not.
- **Nothing is reported twice.** When the end of the boundary compared both
  already, the fallback compares neither again. A difference kept at an
  earlier drop of the same boundary comes first and is reported once.
- **No false count.** An attempt that fails in the middle of an operation
  with a right tally and a right count reports no difference.
- **The tally diagnostic's rustdoc changes with it.** Its "What it catches"
  now begins: "The tally is compared with a read of every reservation once
  per boundary, at its end, whether or not the boundary changed anything, and
  whenever it is dropped in the middle of the boundary (a whole other root
  takes the root's place, or the tally fails where the read does not), or
  dropped by the fallback with the root of an attempt that failed before its
  end (an operation's error, or the end validation; G-147). So, in every
  build, a difference that lasts until the tally is dropped or the boundary
  ends is counted under this name, once, whatever ends the fast attempt." The
  rest of the rustdoc is 0.34.0's.
- **Unchanged.** Authoritative state, every persisted format, the semantic
  hash, and the recorded results. The compares read and write only
  diagnostics.
- **Tests.** `a_wrong_tally_is_counted_when_the_attempt_fails_for_another_reason`
  (the counter reads exactly 1, one fallback is recorded, and the record
  names the broken invariant and then the byte count),
  `an_attempt_that_fails_in_the_middle_of_an_operation_reports_no_difference`,
  `a_wrong_tally_the_boundary_end_reported_is_not_counted_again_at_the_fallback`,
  and `a_boundary_that_changes_nothing_still_compares_its_index_tally_and_count`.
- **New API.** None.

**Checkpoint restore (`canwu-sim`, `canwu-api`, `canwu-fiscal`, and the
performance harness: downstream gap G-148).** One limit is missed: a cancelled
restore can take longer than 2 s to return.
The downstream restores every save through
`CompactedCanwu::from_continuation_checkpoint_json_verified`, and filed that a
large checkpoint takes tens of seconds to restore, which a host can time only
as one call and cannot interrupt. On the reference Linux machine, with the
stage print applied to 0.34.0 (2026-12-24), a checkpoint of 195 MB of JSON with
67,991 domain records took 34.8 s and 28.9 s to restore (the medians of three
restores in each of two runs), and the heap peaked at 3.36 GB. CM Design ruled
three parts (2026-12-24): the stage print, the cancel, and the cut. Two more
savings came as patches of their own. The paged restore is not part of the
package.

0.34.0 and 0.35.0 were compared on the Windows development machine
(2026-12-24, 12:13 to 12:52 UTC), in release builds with the system allocator
and nothing else busy. Both restored a checkpoint of 195,378,063 bytes from the
same world as on the Linux machine (`fiscal-world-profile --preset world
--held-cycles 4 --courts institution --cadence interval --rows restore`), and
0.35.0 read its JSON the direct way. The figures of 0.35.0 below are from this
one machine and this one world.

- **The stage print.** `canwu-sim` has a new cargo feature, `restore-stages`,
  which `canwu-api` forwards. It is a measuring aid for the performance
  harness, off by default, outside the supported API, and applications never
  enable it. With it a continuation restore tells an observer on its own thread
  each stage as the stage ends: the stage's name, and the plugin it worked for
  or an empty string. The harness installs the observer with
  `observe_restore_stages`, which exists only with the feature and is hidden
  from the rustdoc, and reads its own clock and heap counter. The engine reads
  neither time nor memory, no decision reads the observer, and a restore gives
  the same run with it and without it. Without the feature the marks are empty
  functions.
  - **The stage names say which way the JSON was read:** "json: decode the type
    from the text" and "json: compare its encoding with the text" on the direct
    path, "json: parse to a value tree" on the general one. A check that sees
    the cancel flag marks "cancelled: a check saw the flag".
  - **In the harness,** `fiscal-world-profile --rows restore`, built with
    `--features restore-stages`, reports each stage's time, and in an
    allocation-counting build each stage's heap peak and what it holds at its
    end.
  - **Figures of 0.35.0** (medians of three restores in each of two runs, and
    one restore in the allocation-counting build). The named stages cover the
    whole restore. The longest is `canwu-fiscal`'s own activation check: 2.13 s
    and 1.54 s, and 2.21 s at the slowest. On 0.34.0 the same stage took 1.87 s
    and 1.83 s, so no gain in time shows there. Decoding the JSON from the text
    took 1.38 s in both runs and comparing its encoding 0.43 s; the four JSON
    stages of 0.34.0 took 5.8 to 6.0 s together. The restored run holds 1.29 GB
    of heap at the end (0.34.0: 1.26 GB), and freeing it took 1.3 s (0.34.0:
    1.6 s).
- **The cancel.**
  `CompactedCanwu::from_continuation_checkpoint_json_verified_cancellable` is
  `from_continuation_checkpoint_json_verified` with a fourth argument, `cancel:
  &AtomicBool`. `CompactedSimulation` in `canwu-sim` has the same function. The
  host sets the flag to `true` from any thread.
  - **What the restore does.** It checks the flag at each JSON element, at each
    64 KiB it hashes or compares, and once every 1,024 items in its loops. Once
    a check sees the flag it starts no other work, frees what it had built on
    the calling thread, and returns `ErrorCode::RestoreCancelled`
    (`restore_cancelled`: "the caller cancelled the restore; nothing was
    restored"). Nothing is restored, the error says nothing about the
    checkpoint, and the same restore can be started again.
  - **Cancelled and damaged never mix.** The code comes back exactly when one
    of the restore's own checks saw the flag, whatever the layers between made
    of that check's error. When none did, a damaged checkpoint keeps its own
    code and message. A cancelled restore never looks damaged, even when the
    host clears the flag meanwhile. When the flag is set as the restore ends,
    either result may come back.
  - **The host owns the flag and the thread.** The restore never clears the
    flag, so the host sets it back to `false` before the next restore. The
    engine starts no thread: the host decides on which thread it restores, and
    the call returns some time after the work has stopped, because freeing a
    large run takes time too.
  - **Plugins.** `PluginActivationContext::check_cancelled` fails with
    `RestoreCancelled` once the host has asked the restore that activates the
    plugin to stop, and always succeeds outside a cancellable restore.
    `SimulationPlugin` does not change. A plugin that never calls it only
    delays the end of a cancelled restore. Its answer depends on the host and
    not on the run, so a plugin must not decide anything else by it.
    `canwu-fiscal` calls it once every 1,024 records; no other first-party
    plugin calls it.
  - **Limits (CM Design) and figures.** Measured on the Windows development
    machine (2026-12-24, 13:27 to 13:42 UTC) with the checkpoint above, read the
    direct way. The flag was set at 80 points spread over the whole restore
    (`fiscal-world-profile --rows restore-cancel --cancel-points 80`), and all
    80 restores returned `RestoreCancelled`.
    - **All work stops within 1 s of the flag: met.** It took at most 0.26 s.
      For a flag set between two of the points the upper bound is 0.39 s.
    - **The call returns within 2 s with its memory freed: missed.** It took up
      to 2.31 s, and the upper bound between the points is 2.69 s. Two of the 80
      points were over 2 s, both in `canwu-fiscal`'s own activation check. In
      the slowest, the work had stopped after 0.7 ms, and the rest was freeing
      memory. CM Design accepted the miss for 0.35.0 on 2026-12-24. The freeing
      does not change in 0.35.0. G-155, for a later version, has the exit that a
      cancelled restore returns within 2 s on this machine.
    - **The checks slow a restore nobody cancels by at most 1 %: about 0.11 %,
      an estimate.** It is calculated from the 24.2 million checks made while
      the JSON is decoded, at 0.47 ns each, and is not a measured difference.
- **The cut.** Every continuation restore takes it, with or without a flag: all
  of them run one path. Each cut removes repeated work and none removes a
  check. By the review's reading, 0.35.0 accepts no checkpoint that 0.34.0
  refuses and refuses none that 0.34.0 accepts.
  - **The JSON is read straight into the type.** 0.34.0 parsed the text to a
    value tree, decoded the type from the tree, and compared the two to find
    unknown fields. 0.35.0 decodes from the text, encodes the value again, and
    compares that encoding with the text byte for byte. Equal bytes prove that
    the text holds nothing the type dropped. On any difference or error the
    path of 0.34.0 runs in full, so indented or reordered text still restores,
    and every refusal keeps its code and its message.
    `ContinuationCheckpoint::from_json` reads the same way.
  - **The input is hashed once.** The comparison with the stored hash and the
    comparison with the checkpoint's own hash use the same value. Both refusals
    keep their messages and their order.
  - **Checks read the checkpoint in place.** The scenario, the header, and the
    domain records were each copied to be checked. The initial scenario is also
    hashed in place when it is in canonical order, which every snapshot
    requires.
  - **The record store is built once.** The knowledge check builds it, and the
    runtime takes it. Nothing changes a record in between.
  - **The checkpoint hash is computed once, after the last plugin.** 0.34.0
    computed it before the first plugin and again after each one.
    `register_plugin` outside a restore still refreshes the hash.
  - **The final check copies no state.** It hashes the continuation checkpoint
    the restored run would write, and reads the large parts from the run, never
    from the input.
  - **Exit (CM Design).** The median restore takes at most 65 % of 0.34.0's
    time on the same machine, load, and session, and the heap peaks at 2.5 GB
    or less. Both are met. Two runs of each version, in turn, gave medians of
    21.81 s and 21.78 s on 0.34.0 and 9.11 s and 9.05 s on 0.35.0: 41.6 % of
    0.34.0's time. The slowest single restore took 21.99 s and 10.55 s. The heap
    of one restore peaked at 2.31 GB above its start, where 0.34.0 peaked at
    3.36 GB, as on the Linux machine. The peak of 0.35.0 lies in
    `canwu-fiscal`'s own activation check.
- **Two more savings, each a patch of its own.**
  - **The evidence search.** A checkpoint, a seal, and a restore find the
    initial-scenario record of a current record through the scenario's index.
    0.34.0 scanned every initial record for each. The index answers only after
    the record it names was compared by reference and version, and every other
    case runs the full search of 0.34.0. So the answer is the same for any
    index, and a sound run never starts the full search.
  - **Fiscal's activation check.** It compares each expected record as it
    builds it and then frees it, so it no longer holds a second copy of the
    fiscal records. The records refused, the messages, and the fault named
    first are unchanged.
  - **Figures.** The stage "round trip: find the evidence it needs" took 0.37 s,
    and 0.62 s on 0.34.0. In the stage "plugin: its own activation check" of
    `canwu-fiscal` the heap peaked at 2.31 GB, of which 1.94 GB was held when
    the stage began; on 0.34.0 it peaked at 2.75 GB, from 1.91 GB. Both savings
    are in the build that gave the restore times and the heap peak above, and
    nothing was measured without them.
- **A changed refusal.** The order of a continuation restore is now: the stored
  continuation hash, the checkpoint's own hash, the state checks, each plugin
  (its registration, its record check, and its own activation check), then the
  checkpoint hash, then the round trip. In 0.34.0 the checkpoint hash came
  before the first plugin.
  - **A checkpoint that fails both a plugin's check and the checkpoint-hash
    check now reports the plugin's error,** with the plugin's code: for example
    `PluginManifestMismatch`, or the error of the plugin's own activation
    check. 0.34.0 reported `InvalidSnapshot`, "continuation state and journal
    frontiers do not reproduce the checkpoint hash". The checkpoint is refused
    either way.
  - **The message of the checkpoint-hash refusal is longer:** "continuation
    state and journal frontiers do not reproduce the checkpoint hash after the
    plugins were registered". Its code is still `InvalidSnapshot`.
  - **A sound checkpoint restored with one plugin too many,** while
    registration is still open, is now refused with that message. 0.34.0
    refused it with "continuation checkpoint is not the closure of the state it
    restores". The code is `InvalidSnapshot` in both.
  - **Unchanged:** a checkpoint that does not match the stored continuation
    hash, or its own hash, is still refused first, before any plugin is asked.
  - **One message is gone** from the continuation restore: "snapshot contains
    duplicate domain record references". It could not be reached, because the
    order check before it already refuses two equal references.
- **Unchanged.** Every persisted format, every hash that is written, the
  semantic hashes, and the run a restore gives. G-148 changes how a checkpoint
  is read and checked, and nothing a checkpoint holds. In the four months of the
  world above, which holds neither production nor movement, 0.34.0 and 0.35.0
  wrote the same checkpoints, seals, and archive while both builds still carried
  version 0.34.0.
- **Tests.** In `canwu-sim`, `runtime/tests/restore_cancel.rs`:
  `a_cancel_seen_by_any_check_ends_the_restore`,
  `a_flag_that_stays_clear_changes_nothing`,
  `the_host_flag_stops_a_restore_before_it_starts_and_inside_a_plugin`,
  `a_damaged_checkpoint_keeps_its_own_error`,
  `a_plugin_refuses_before_the_checkpoint_hash_is_compared`,
  `the_last_check_reads_every_large_part_from_the_restored_run`,
  `the_scenario_order_check_answers_as_ordering_a_copy_does`, and
  `the_direct_reading_of_the_text_accepts_and_refuses_what_the_general_one_does`.
  For the evidence search:
  `the_index_finds_the_initial_records_the_full_search_finds` and
  `checkpoints_and_seals_are_the_same_bytes_as_with_the_full_search`. In
  `canwu-fiscal`:
  `a_cancelled_restore_stops_inside_the_fiscal_activation_check` and
  `the_audit_refuses_each_fault_and_names_the_first`. These twelve pass in
  the full workspace suite, and so do the existing damaged-checkpoint tests,
  whose assertions are unchanged.
- **New API.**
  `CompactedCanwu::from_continuation_checkpoint_json_verified_cancellable`, and
  the same function on `CompactedSimulation` in `canwu-sim`;
  `PluginActivationContext::check_cancelled`; `ErrorCode::RestoreCancelled`.
  The cargo feature `restore-stages` and `observe_restore_stages` behind it are
  a measuring aid and not part of the supported API. Design:
  `docs/proposals/checkpoint-restore-cancel.md`.

**Movement capacity pools retire (`canwu-movement`: downstream gap G-149,
engine finding E-42).** Up to 0.34.0 every capacity pool ever
offered counted against `pools_per_runtime` (256) for the life of the run.
Nothing removed a pool, so the 257th offer of a run was a recorded
`limit_exceeded` rejection, for good.

- **Retirement.** A pool that no kept booking names leaves the runtime at the
  first lifecycle settlement more than 7 days after its window ended, so 256
  bounds the pools kept at once, not over a run's life. The 7 days are the
  plugin's outcome retention (`outcome_retention_minutes`), which now covers
  pools too. The retirement runs before that boundary's operations.
- **A retired identity is never used again.** An offer that names it is a
  `Conflict`, a custodian's late extension included, and the conflict is
  decided before the pool limit. A booking request or a revocation that
  names it is `NotFound`.
- **A late booking request** is therefore rejected and leaves no booking, so
  the rejection does not stop its leg from departing without the capacity. A
  lost booking it was meant to replace stays, and the leg then fails. A host
  must read the outcome.
- **Formats and hashes.** New field `MovementState::retired_pools`
  (`BTreeSet<String>`), left out while empty, so a record's bytes are
  unchanged until a pool retires. New `MOVEMENT_SEMANTIC_HASH`
  `7515760763bd6c01b93912c26e54ca418ef5fa0467dd9716d0ed462e8a287ba0`, BLAKE3
  of the line `canwu-movement plugin semantic hash 0.35.0: a capacity pool
  that no kept booking names leaves the runtime at the first lifecycle
  settlement more than the outcome retention after its window ended, before
  that boundary's operations; its identity stays reserved for the life of
  the run, and an offer of a retired identity is a conflict, decided before
  the pool limit` (one line, one space after each comma, colon, and
  semicolon). The report schema hash is unchanged, and no format number
  moves.
- **The source-incompatible change.** An exhaustive `MovementState { .. }`
  literal outside the crate needs the new field. No new operation, error
  code, event, or limit. `pools_per_runtime`, `outcome_retention_minutes`,
  and `OfferPool` keep their types and values with the new meaning above.
- **Upgrade notes.** Move any pin of `MOVEMENT_SEMANTIC_HASH`. Read the
  outcome of every booking request. Never offer a pool under an identity a
  retired pool had. Code that reads a pool more than 7 days after its window
  ended must take its figures from elsewhere, because the pool is gone.
- **Known limits.** The set of retired identities never shrinks: about 2,600
  identities and some 90 KB over 100 years at 26 pools a year, and about
  24,000 identities and 0.8 MB at 20 pools a month (both estimated at 33
  bytes an identity, not measured). A pool whose window ends far in the
  future and whose custodian has died stays: nobody can shorten it. No test
  covers a pool freed by something that closes its last booking in the same
  boundary as the command that needs the room.
- **Tests and design.** `a_pool_retires_after_its_window_unless_a_kept_booking_names_it`,
  `a_run_offers_more_pools_than_it_keeps_at_once` (1,024 pools), and
  `a_root_keeps_retired_identities_apart_from_live_ones`, in
  `tests/movement_pool_retirement.rs`. Design:
  `docs/proposals/movement-pool-retirement.md`.

**A cancelled execution gives back its lease (`canwu-production`: downstream
gap G-164).** Up to 0.34.0, `CancelWorkOrder` on a work order whose execution
was running left the execution's resource participant open for good. Each one
held one of the holder's 16 open leases and one of the run's 1,024, its units,
its locks, and its report reservation. After 16 such cancels the holder got no
new lease, and every production archive commit that selected the execution
failed.

- **The cancel.** It now completes the execution's resource participant, for
  a single command and for a batch item. That frees all of the above. The
  execution joins the archive list once the completion is acknowledged.
- **What the holder sees.** No output is credited. The reserved report is
  still published, as after a finished execution; it contains what the
  holder's report grant allows and does not say that the work was cancelled.
- **Without room in the resource root,** the completion is retried for 2,047
  minutes and then dropped with a `RESOURCE_INGRESS_SKIPPED_EVENT`. Until it
  settles, the lease stays open and the execution stays off the archive list.
- **Restore** now accepts a cancelled execution whose participant has
  completed, which 0.34.0 refused.
- **A root carried into a new run** lists for the archive only ended
  executions whose lease is released.
- **The archive** takes an ended execution or facility project although an
  operation that names it settled after its end, such as a rejected cancel in
  a batch or an abort of its released lease. Before, one such outcome failed
  every commit that selected the record. `terminal_at` stays the end of the
  work, so an archived outcome's `settled_at` may be later.
- **Formats and hashes.** New `PRODUCTION_SEMANTIC_HASH`
  `d1f9ea1d580dcd5e774f053cdcab1aca1a760e47cd1738adcdccfaaf21919897`, BLAKE3
  of the line in the constant's rustdoc. No record, packet type, public
  function, or format number changes. Two error texts now say "ended" where
  they said "settled".
- **Upgrade notes.** Move any pin of `PRODUCTION_SEMANTIC_HASH`. A host sends
  no `CompleteExternalParticipant` after a cancel; one it still sends changes
  nothing. For an open cancelled execution in a carried root, or after the
  drop above, it sends one: `CompleteExternalParticipant`, or
  `AcknowledgeParticipantCompleted` if the participant had completed already.
  It never sends the first for work that has not ended: before the participant
  is consumed, the rejection uses up the step's one key and the participant
  stays open for good; once it is sent while the work runs, a save taken
  before that work ends can't be restored.
- **Known limit.** Production closes its own lease only if it was told of the
  consumption (`AcknowledgeParticipantConsumed`), as for a finished execution.
  Otherwise the resource side is freed, and the production lease stays open
  (downstream gap G-162, planned for 0.36.0).

The source-incompatible changes:

- None in the supported API for G-146, G-147, and G-164: no public item is
  removed, no trait gains a required method, no enum gains a variant, and no
  supported struct gains a field. One constant is added.
- G-149 adds the public field `MovementState::retired_pools`, so an exhaustive
  `MovementState { .. }` literal outside the crate needs it.
- None for G-148. It adds beside what exists: one function on `CompactedCanwu`
  (and on `CompactedSimulation` in `canwu-sim`), one method on
  `PluginActivationContext`, and one `ErrorCode` variant. No existing function
  changes its signature, `SimulationPlugin` gains no method,
  `PluginActivationContext` has no public field, `ErrorCode` is
  `#[non_exhaustive]`, and `canwu-fiscal` changes no public signature. A host
  that reads the error of a refused continuation restore reads "A changed
  refusal" above: that is a change of behaviour, not of source.

Upgrade notes:

- **Pin `=0.35.0`** for `canwu-api` and every extension, and write fresh saves
  with 0.35.0. There is no migration: the exact engine-version check refuses
  every 0.34.0 save, and a run that registers a crate-versioned plugin would
  also be refused by that plugin's version. Keep the 0.34.0 engine to read
  0.34.0 data. Move the pins of `MOVEMENT_SEMANTIC_HASH` and
  `PRODUCTION_SEMANTIC_HASH`, if you hold them; no other semantic-hash pin
  moves.
- Keep reading `resource_settle_fallback_count(run.plugin_host_diagnostics())`,
  `run.plugin_host_diagnostics().uncounted()`, and the tally mismatch count,
  as since 0.34.0. All three are 0 on valid input, and any of them above 0
  is an engine fault to report.
- Read the index mismatch count too:
  `run.plugin_host_diagnostics().count(canwu_resource::PLUGIN_NAME,
  canwu_resource::RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC)`. A quiet run
  has none, and any one is an engine fault to report. Like the other counts
  it is not saved and a fork or a restored run starts with none, so a host
  that checks a whole session reads it before dropping or replacing a run,
  reads each fork's, and adds them up.
- A boundary that raises the index mismatch count or the tally mismatch count
  raises the fallback count too. The tally mismatch count and the fallback
  count can now rise where 0.34.0 counted nothing: in an attempt that failed
  for another reason, and in a boundary that changed nothing.
- A fallback's `fast_attempt` text can now carry a second clause after "; ":
  the running byte count's difference. A host that shows or stores the text
  needs no change; a host that compares it with a fixed string does.
- **The shorter restore needs no change.** Every continuation restore takes it.
  Pass the JSON exactly as `ContinuationCheckpoint::to_json` wrote it. Text in
  another form (indented or reordered, say) still restores, but through the
  general path of 0.34.0, which builds a value tree.
- **To cancel a restore,** call
  `CompactedCanwu::from_continuation_checkpoint_json_verified_cancellable` with
  an `AtomicBool`, on a thread the host can wait for. Set the flag to `true`
  from another thread, expect `ErrorCode::RestoreCancelled` (or the restored
  run, when the flag was set just as the restore ended), and set the flag back
  to `false` before the next restore. The call returns some time after its
  work has stopped, because it frees what it had built.
- **A plugin of your own with a long activation check** calls
  `PluginActivationContext::check_cancelled` every few thousand records and
  returns its error. It decides nothing else by it.
- **If you read the error of a refused continuation restore,** see "A changed
  refusal" under G-148: a checkpoint that a plugin refuses and whose checkpoint
  hash is wrong as well now reports the plugin's error, and one message is
  longer.
- **Leave `restore-stages` off** in every application build. To see the stages
  of a restore, build the performance harness with `--features restore-stages`
  and run `fiscal-world-profile --rows restore`.

Known limits:

- **An incident can stop a letter (`canwu-correspondence`: downstream gap
  G-160, planned for 0.36.0; as in 0.34.0).** When an incident settles in the
  same boundary as the letter's own next step, that step is dropped. Unless
  the incident itself moves the letter on, nothing schedules the step again,
  and the letter stays where it is, with no error and no event. Until then,
  send no incident for the minute of a letter's own step: look in
  `pending_ingress()` for a correspondence packet of that operation key, which
  start and recovery packets carry inside `request`.
- **A save between two boundaries of one minute can fail to load
  (`canwu-production`: downstream gap G-168, planned for 0.36.0; as in
  0.34.0).** When a facility project completes, its resource participant
  completes one boundary before production is told, in the same minute.
  Production's restore check refuses a save taken in between. Save only when
  no boundary is due at the present minute: nothing in `pending_ingress()` is
  due by then, and no scheduled work is. When `advance_canonical` returns
  without an error, the run is in that state. A host that calls
  `step_canonical` or `settle_boundary` instead calls
  `advance_canonical(SimDuration::ZERO)` before it saves, which settles
  whatever is still due at the present minute.
- **What the index compare catches** (the proposal's words): "a difference
  that is gone before the compare isn't caught, even when a pass read the
  index in between: a later write of the same boundary corrected it, or the
  demand it concerned left the root (a cancel, an expiry, an operation taken
  back). Only the debug builds' compare at every read catches it." A release
  build compares once per boundary.
- **The running count of a half-written root.** When the fast attempt fails
  in the middle of an operation, the running count is compared only if the
  root still encodes. A count that is wrong on a root that does not encode is
  not named in the fallback's record; the boundary still falls back.
- **The cost of the index compare is measured by hand,** in a release build,
  by an ignored test that asserts nothing about time. No test fails if the
  compare becomes slower.
- **Checkpoint restore: a large one still takes seconds.** The 195 MB
  checkpoint above took about 9 s and 2.31 GB of heap on the Windows development
  machine. That meets the exits of 65 % and 2.5 GB there; the figures cover no
  other machine, no other world, and no game's save. A cancelled restore of it
  took up to 2.31 s to return, over the limit of 2 s. CM Design accepted that
  for 0.35.0 and left the rest to G-155.
  - **Some stretches have no check.** Freeing what was built is the longest: it
    took nearly all of the 2.31 s of the slowest cancelled restore. Freeing a
    finished run takes less: 1.3 s on the Windows development machine (1.6 s on
    0.34.0, and 1.2 to 1.5 s on 0.34.0 on the reference Linux machine). The
    others are single copies, what a decode does after its last element (the
    knowledge ledger builds its indexes there, longer with more knowledge), and
    putting the runtime together. The proposal lists each with an estimate from
    0.34.0's stages. On 0.35.0 none of them is measured by itself; at the 80
    points all work had stopped within 0.26 s, with an upper bound of 0.39 s
    between them. No test can find a missing check.
  - **Text the engine did not write is outside the targets.** Indented or
    reordered JSON takes the general path, which checks the flag only between
    its steps and builds the value tree. The longest such step took about 2.7 s
    for the checkpoint above on 0.34.0, on the reference machine. This path is
    slower, and no figure of 0.35.0 covers it. Nothing tells a host which path
    its text took; only the stage names of a `restore-stages` build do.
  - **A plugin's own activation check runs to its end** unless the plugin calls
    `check_cancelled`. Of the first-party plugins only `canwu-fiscal` does.
  - **A plugin can return `RestoreCancelled` by itself,** with the flag clear,
    and the restore passes it on. Only a plugin that runs a cancellable restore
    of its own inside its check could.
  - **Only one restore function takes a flag.** The restore from a typed
    `ContinuationCheckpoint`, the snapshot loaders, and the paged restore have
    no cancel. The paged restore is not measured and not changed.
  - **What a plugin receives at activation is unchanged:** a copy of its
    records. That copy and the rest of `canwu-fiscal`'s own check are filed as
    G-155, not in this release.
  - **The full evidence search can still run:** once just before a refusal, and
    for each affected record of a snapshot whose `initial_scenario` a host
    edited in place. It then costs what it cost in 0.34.0.
- **Two copies stay** on the resource fast path, as in 0.34.0: a production
  output batch copies the root once for the batch, and the demand-expiry
  sweep once for the sweep.
- **Production still copies its root for each operation.** It is filed as
  G-143, not in this release.
- The known limits of 0.34.0 stand, except two that this release answers:
  "The fallback's candidate choice reads the requester index" (G-146), and
  "A tally still wrong when the fast attempt fails for another reason is
  neither compared nor counted" with the uncounted tally difference and the
  two untested hunks listed beside it (G-147: the compare before the fallback
  takes the place of those hunks, and the proposal no longer lists them as
  untested).

Version 0.34.0 is a pre-1.0 minor release with three packages, each described
below under its own lead, all in `canwu-resource`.
One finishes what 0.33.0 left of the resource lifecycle settle's cost for each
operation: an operation on the fast path no longer copies the live root for
its rollback or encodes it for the byte cap (downstream gap G-144).
One removes three scans of the base settlement that grew with the square of
the passes in one boundary, and adds the release's one public item, the name
of a plugin host diagnostic (downstream gap G-145).
One makes the resource archive's step estimate cover what a horizon step
really reads and writes (hardening items H1 and H2 of downstream gap G-140):
the read limit now also bounds the enqueue's read-back, and the write charge
is the encoded size computed from the index.
No format number moves and no plugin moves its semantic hash. As with any
version change, the engine version in every checkpoint hash changes,
first-party plugins that take their plugin version from the crate version
report a new one, and the exact engine-version check rejects 0.33.0 saves. The
release breaks no build against the supported API; one doc-hidden diagnostic
struct gains a field (see "The source-incompatible changes" below). So pin
`=0.34.0` and write fresh saves; nothing written by 0.33.0 loads.

Each package has a proposal under `docs/proposals`. The proposal, this entry,
and the rustdoc of the changed items are the contract:

- No rollback copy and no root encode for each resource operation
  (`canwu-resource`: downstream gap G-144; `resource-operation-undo-log.md`).
- The base settlement's scans (`canwu-resource`: downstream gap G-145; the
  section "The reservation tally" of `resource-operation-undo-log.md`).
- The archive step estimate (`canwu-resource`: hardening items H1 and H2 of
  downstream gap G-140; `resource-archive-step-estimate.md`, beside
  `resource-archive-horizon.md`).

Formats and hashes. Nothing in this table changes; each row says why:

| Item | 0.33.0 | 0.34.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation checkpoint formats | 9, 9, 6, 7, 5 | 9, 9, 6, 7, 5 | unchanged; the engine version in every checkpoint hash changes, as with any version change |
| Plugin descriptor (every plugin) | — | — | unchanged: no plugin registers a new system, schema, stream, ingress, or event; a plugin host diagnostic is not part of a descriptor |
| `canwu-resource` plugin | version `0.33.0` (the crate version); `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b80…f725` | version `0.34.0`; `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b802c143b0c9e200a50039259cdc7b02f9a6ff3759a4404b56d9836f725` | no format number moves and the hash line is unchanged: the undo log and the running byte count give the same answers, recorded results, digests, and record bytes for the same inputs, and the log is never persisted and compares equal to any other (G-144); the step budget is a host choice and never state, and the boundary checks the room, never the budget (H1, H2) |
| `canwu-resource` plugin, the reservation tally (G-145) | — | — | nothing persisted or hashed: the tally and the index-summed remainder are the same sums over the same records, and the tally is never serialized, hashed, or compared |
| `canwu-production`, `canwu-economy-reference`, and `canwu-force-supply-reference` plugins | version `0.33.0` (the crate version); `PRODUCTION_SEMANTIC_HASH` `3aee66c4…570d`; `ECONOMY_SEMANTIC_HASH` `c1b679b5…e508`; `FORCE_SUPPLY_SEMANTIC_HASH` `f0173595…8b31` | version `0.34.0`; the three hashes unchanged | no code of these crates changes; production's manifest moves its `canwu-resource` pin with the version |
| Resource archive blob format, and the lookup page and filter page encodings | blob format 1 | blob format 1 | unchanged; the step estimate decides which units a step takes, never how an object is written |
| `ErrorCode`, `ResourceError` | — | — | no new variant |

Plugin semantic hashes. No hash line changes in 0.34.0, so the four 0.32.0
values stand and a host moves no semantic-hash pin. A semantic hash moves when
handler behaviour changes. In this release no handler settles a boundary
differently. The undo log and the running byte count are another route to the
same proposal, which the unit tests compare byte for byte with the copy route
and with 0.32.0's route.
The reservation tally and the index-summed remainder are the same sums over
the same records, each checked against the scan it replaces (G-145).
The step estimate is part of the host's prepare, outside every boundary: the
budget is a host choice and never state, and the boundary checks the room,
never the budget. A host that sets byte limits prepares other steps than it
did on 0.33.0, as it would with another budget, and each step settles as the
same step settled before.

Plugin versions. A plugin whose version is its crate version reports `0.34.0`:
`canwu-correspondence`, `canwu-culture` (both plugins),
`canwu-history-research`, `canwu-information`, `canwu-law`, `canwu-movement`,
`canwu-production`, `canwu-resource`, `canwu-society`, `canwu-technology`,
`canwu-economy-reference` (the plugin and its evidence plugin), and
`canwu-force-supply-reference`. The fixed versions do not move: `canwu-fiscal`
`0.8.0-experimental`, `canwu-military` `0.31.0`, the Ming fiscal adapter `2`,
and the reference world `1`. So every checkpoint hash of a run that registers
a crate-versioned plugin changes, as at every release.

**No rollback copy and no root encode for each operation (`canwu-resource`:
downstream gap G-144).** After 0.33.0 an accepted resource pass still paid two
costs that grow with the open demands and the live records, once for each
operation: a copy of the whole live root, kept to take the operation back,
and a second copy, split and encoded to count the bytes the byte cap bounds.
Both are gone from the fast path.

- **The undo log.** On the fast path each operation notes the prior value of
  what it writes, and a take-back restores what was noted. The record maps,
  the indexes, and the archive candidate queues are logged by key, the first
  time the operation writes a key. Every other persisted field is copied
  whole at the operation's start, among them the scalars, the limits, the
  definitions and units, the run budget, the lease and participant books, the
  archive head, the two ledgers, and the archive horizon. These are small, or
  grow with leases, holders, and hot records, never with the open demands or
  the passes. The take-back routes are the three 0.33.0 had: the apply error
  of every rejection, the room shortage, and the byte cap's `LimitExceeded`.
- **The running byte count.** The fast path's limit check reads a count kept
  from what was written: by entry for the maps the log writes, and by field
  for the rest, each field encoded again only when it differs from what was
  counted. The first limit check builds the count from the whole
  root. Subsequent checks update it from changed entries. If the count is
  discarded, the next check rebuilds it. A take-back restores the count
  along with the root.
- **The comparison, in every build.** After validation, if a count remains,
  the plugin compares the running count with the size of the
  encoded root, counted from a copy as 0.33.0 counted it. The reference stays
  copy-based so that it does not depend on the count it checks (CM Design's
  ruling). A difference ends the fast attempt: the boundary falls back to the
  per-operation path, and the fallback's diagnostic records it with the
  message "the running byte count (…) differs from the encoded root's (…)".
  A count dropped in the middle of a boundary is compared the same way just
  before the drop, and the end of the boundary reports the first such
  difference. What the comparison catches, and what only a debug build
  catches, is under "Known limits".
- **Never state.** `ResourceState` gains a non-public field for the log,
  marked `#[serde(skip)]`: it is not serialized, not hashed, and equal to any
  other log, so root equality, encodings, and hashes do not see it. A clone,
  a fork, a decoded root, a restored root, and an assembled root start with
  an empty, inactive log. Outside an operation every write goes straight
  through, so a host's calls to public methods return what they returned.
- **What keeps the copy.** The log runs only on the fast path. The fallback,
  the public `ResourceState::apply_operation`, and every other caller keep
  the whole-root copy and the copy-based count. Two copies stay on the fast
  path, neither of them once for each operation: a production output batch
  copies the root once for the batch, and the demand-expiry sweep once for
  the sweep. `resource-settle-bench` prints what one such copy costs
  (`"root_copy"`).
- **A take-back keeps the count right.** A take-back on the log notes again
  every key and every requester the operation wrote, and a whole-root copy
  that may be put back (the expiry sweep's, an output batch's candidate) is
  held, so a count taken inside an operation that is then taken back, or
  between a copy and its return, follows the root. A build of this package
  had that wrong, and it was fixed before any release; no published version
  had the fault. Two regression tests pin the two cases:
  `the_stale_count_bug_a_take_back_on_the_log_after_the_limit_checks_count`
  and `the_stale_count_bug_a_whole_root_copy_put_back_after_a_count`.
- **Debug builds check more and run slower.** After every take-back on the
  log, the restored root must equal a copy taken at the operation's start.
  After every operation that settles on the log, the log applied to a copy of
  the result must give that start copy back, so a write the log missed fails
  the suite that made it. And the running count must equal the copy-based
  count after every operation. So on the fast path a debug build copies the
  root twice more for each operation and counts its bytes twice. A release
  build does none of this.
- **Unchanged.** Authoritative state, every persisted format, the semantic
  hash, and the recorded results: outcomes, skips, deferrals, events,
  digests, the bytes of every written record, and every `NoRoom` decision are
  the same as 0.33.0's for the same inputs. Any failure of the fast attempt
  falls back to the per-operation path, which is 0.33.0's, and is counted as
  before. No public signature or type changes, the types of `ResourceState`'s
  public fields included.
- **Measured settlement time per boundary.** The release benchmark
  (`resource-settle-bench`) used one demand per accepted pass and no archive
  history. The three builds ran in rotating order on a quiet machine for
  five rounds. Each time below is the median of five three-sample medians.

  | Accepted passes | 0.33.0 | G-144 alone | 0.34.0 | Speedup over 0.33.0 |
  | ---: | ---: | ---: | ---: | ---: |
  | 256 | 162.1 ms | 25.6 ms | 23.4 ms | 6.9× |
  | 512 | 628.2 ms | 55.0 ms | 48.2 ms | 13.0× |
  | 2,048 | 10,469.6 ms | 320.2 ms | 203.0 ms | 51.6× |

  With 2,048 demands held fixed, the same three pass counts took 47.5,
  67.4 and 202.7 ms on 0.34.0, down from 840.5, 1,762.7 and 10,390.7 ms.
- **New API.** None.

**The base settlement's scans (`canwu-resource`: downstream gap G-145).** With
the copy and the encode gone, what still grew faster than the number of
accepted passes was the base settlement itself. Three scans in
`ResourceState::allocate`, 0.32.0 code, were the cause. Each ran once for each
allocation pass over every live reservation or demand: the sum of what the
active reservations hold on each account, the count of active reservations,
and the remainder of the requester's open demands. The live reservations and
demands grow with the passes, so the total grew with the square of their
number.

- **The remainder.** On the fast path an allocation sums its requester's
  open-demand remainder over the requester index that 0.33.0 built for the
  boundary. The fallback, and every caller off the fast path such as the
  public `ResourceState::apply_operation`, read every demand for it, as
  0.33.0 did, so a fault of the index cannot reach the fallback's remainder.
- **The reservation tally.** On the fast path an allocation reads what the
  active reservations hold on each account it draws from, and how many are
  active, from a tally kept for the boundary. The tally is built with one
  read of every reservation at the boundary's first allocation, and the undo
  log marks every reservation written since the tally last read, so each
  read counts only those again. The tally plays no part in serialization, hashing or root
  equality. A clone starts without one. The fallback and every caller off the fast path
  never build or read it.
- **The checks.** Debug builds compare the tally with a read of every
  reservation at every allocation pass and after every operation of the fast
  path. Every build checks a retained tally after validation and checks
  it before discarding it during settlement. A difference fails the fast attempt with "G-145: the reservation
  tally differs: …", and the boundary falls back to the per-operation path.
  The proposal lists every site that drops a count or a tally ("Where a
  count or a tally is dropped").
- **The diagnostic, the release's one public addition.** A tally difference
  is also counted by itself. `RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC` is
  the name `canwu.resource.settle_tally_mismatch.v1`, exported beside
  `RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`. Its rustdoc is the contract, quoted
  here in full (links shown as code):

  > The name of the plugin host diagnostic a fast attempt leaves when its
  > reservation tally differs from a read of every reservation (G-145),
  > beside the fallback (`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`) the same
  > attempt then takes: a JSON object of the boundary id, its time, and the
  > difference. A quiet run has none; any one is a stop for review. Count
  > them with `PluginHostDiagnostics::count` under `crate::PLUGIN_NAME`
  > and this name, as `resource_settle_fallback_count` counts the
  > fallbacks.
  >
  > **What it catches.** The tally is compared with a read of every
  > reservation once per boundary, at its end, and whenever it is dropped
  > in the middle of the boundary (a whole other root takes the root's
  > place, or the tally fails where the read does not). So, in every build,
  > a difference found at a drop is counted under this name whatever then
  > ends the fast attempt, and a difference still held when the attempt
  > reaches its end compares is counted even when the running count's
  > difference ends it. A tally that differs but is never dropped, in an
  > attempt that fails before its end compares (an operation's error, or
  > the end validation), is neither compared nor counted: the boundary
  > still falls back. A difference that a later write to the same reservation corrects
  > within the boundary is not: a release build would need the read of
  > every reservation after every operation that the tally exists to avoid.
  > Such a difference is caught by the debug builds' compare at every
  > allocation pass and after every operation of the fast path, and by the
  > unit tests' property test, which compares the tally with the read after
  > every step, on its seeds that take a release build's route as well.

  Each difference is counted once. The count is the run's own, like the
  fallback count: it is not saved, a new, restored, or forked run starts at
  0, and it is exact while `uncounted()` is 0.
- **Unchanged.** Authoritative state, every persisted format, the semantic
  hash, and the recorded results. Every recorded quantity is the same sum
  over the same set, and an account's sum overflows exactly when the scan's
  would.
- **Growth from 512 to 2,048 accepted passes.** In the one-demand-per-pass
  runs above, settlement time grew 16.67× on 0.33.0, 5.83× with G-144 alone
  and 4.21× on 0.34.0. All 405 samples recorded zero fallbacks. Only the
  0.34.0 build tracked tally mismatches, with zero in all 135 samples.
- **New API, `canwu-resource`.** `RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`.

**The archive step estimate (`canwu-resource`: hardening items H1 and H2 of
downstream gap G-140).** `ResourceArchiveStepBudgetV1` keeps its shape, its
default (16,384 records and no byte limits), `suggested()` (1,024 records,
8 MiB read, and 2 MiB written), and `MIN_RESOURCE_ARCHIVE_STEP_BYTES` (1 MiB).
The 0.33.0 budget omitted the verification reads after storage. It also
charged 900 bytes per carried or selected key, below the cost of rewriting
its lookup path. Measured on 0.33.0 at `suggested()` in the stress
row of G-140's test 26, a step's enqueue read up to 10.7 MB against the 8 MiB
limit, and carry steps wrote up to 2.65 MB against the 2 MiB limit.

- **`max_read_bytes` covers the read-back (H1).** The limit now bounds two
  reads together: reads used to plan the step and the
  enqueue's read-back, which is what
  `PreparedResourceArchiveBatchV1::store_and_verify` loads again after it
  stores the step's objects. That is the new directory, its blobs, membership
  and temporal pages, the carried blobs, the new lookup pages on the paths of
  the keys the step archives or carries, and every new filter page. Pruned
  lookup pages are written but not read back, so they charge nothing here.
- **`max_write_bytes` is charged by encoded size (H2).** Every unit is
  charged the encoded size of what it adds to the commit: its record in a
  blob, its membership and temporal entries, the framing of each blob or page
  it opens, its share of the directory, the rewrite of the lookup pages on
  its key's path, and the filter pages its insert changes. The lookup rewrite
  is computed from the index pages the prepare read; there is no constant for
  each key. Carry, filter, and opening steps are charged exactly what they
  write. A pruned leaf is still charged its stored size plus 700 bytes, an
  estimate; on a step that prunes, the whole write charge is therefore an
  estimate and may pass the limit.
- **The read-overshoot rule is unchanged.** The planner can exceed the read limit
  by its progress unit (`forced`) or by the one unit it reads and turns down.
  Every charge made while units are chosen is checked against what is left.
  The charges known only once the step is assembled (the directory, the
  previous receipt's place, and on a step that prunes the lookup read-back)
  are made first at an upper bound and then at their exact size, which only
  lowers the charge. So for every step that took no forced unit, the reads
  plus the read-back, less the unit turned down, stay within the limit.
- **A carry unit's read-back is part of the unit.** A unit is a source blob,
  its keys' lookup paths, and now their read-back. The prepare prices every
  key of the unit before it takes the unit, so the read limit never ends a
  chunk inside a blob; only the write limit or `max_records` does, as in
  0.33.0. The first carry unit is still taken whatever the read limit. It now
  carries its read-back, so a forced step can pass the read limit by up to
  one blob's read-back, and it reports `forced`.
- **A key's share of lookup read-back can be negative.** A key that splits a leaf already
  holding a key the step adds takes the split pages without an added key out
  of the read-back. The planner uses signed amounts for these changes. The
  total read-back for a step is always nonnegative.
- **Step boundaries.** A budget with both byte limits `None` plans byte for
  byte as 0.33.0 did. With byte limits a step may now take fewer units, so a
  byte-limited run's step boundaries differ from 0.33.0's. Each step still
  commits the same kind of object and verifies the same way.
- **The diagnostic estimate.** `ResourceArchiveStepEstimateV1`
  (`#[doc(hidden)]`, diagnostic only, not a host contract) gains
  `read_back_bytes: u64`, the read-back charged against `max_read_bytes`
  beside `read_bytes`. The struct is now `#[non_exhaustive]`.
- **Unchanged.** State, every format, and the semantic hash: the budget and
  the estimate are never state, and no stored object changes its layout.
- **Measured** (G-140 test 26, `resource-archive-profile --preset horizon` at
  `suggested()`, release build). All twelve cases finished within the month.
  Planned cases took 2–8 steps. At triple volume with 3.5 carried records
  per leaving record, the stress cases took 15 steps at half outcomes and
  17 at all outcomes. Read-back matched the charge on all 160 steps. The
  largest carry write was 2,096,948 bytes. The largest enqueue read was
  8,442,098 bytes, including 8,346,784 for accepted work and 95,314 for
  the declined record. The slowest step took 216 ms during concurrent builds.
- **New API.** None in the supported API.

The source-incompatible changes:

- None in the supported API: no public item is removed, no trait gains a
  required method, no enum gains a variant, and no supported struct gains a
  field.
- One doc-hidden item changes. The `#[doc(hidden)]`
  `ResourceArchiveStepEstimateV1` gains the pub field `read_back_bytes`: a
  struct literal or an exhaustive pattern of it outside the crate no longer
  compiles. It is now also `#[non_exhaustive]`, so later fields will not
  break such code again. The type is diagnostic only: its rustdoc says it
  "may change or go in any release".

Upgrade notes:

- **Pin `=0.34.0`** for `canwu-api` and every extension, and write fresh saves
  with 0.34.0. There is no migration: the exact engine-version check refuses
  every 0.33.0 save, and a run that registers a crate-versioned plugin would
  also be refused by that plugin's version. Keep the 0.33.0 engine to read
  0.33.0 data. No semantic-hash pin moves.
- Keep reading `resource_settle_fallback_count(run.plugin_host_diagnostics())`
  and `run.plugin_host_diagnostics().uncounted()`, as since 0.33.0. Both are
  0 on valid input, and either above 0 is an engine fault to report. A
  running byte count that differs is one more thing a fallback can record.
- Read the tally mismatch count too:
  `run.plugin_host_diagnostics().count(canwu_resource::PLUGIN_NAME,
  canwu_resource::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC)`. A quiet run
  has none, and any one is an engine fault to report. Like the fallback
  count it is not saved and a fork or a restored run starts with none, so a
  host that checks a whole session reads it before dropping or replacing a
  run, reads each fork's, and adds them up.
- The same byte budget now gives smaller steps, because a step's enqueue
  read-back is charged against it. A host that sets `max_read_bytes` or
  `max_write_bytes` on its horizon steps gets other step boundaries than on
  0.33.0, and may need more steps for the
  same advance, because the read-back now counts against the read limit.
  Check that an advance and its prune pass still end inside the interval
  between advances (see the limits under "Known limits"), and record again
  any step count or digest pinned on a byte-limited advance. A host that sets
  no byte limit sees no change.
- Code outside the crate that builds or destructures the doc-hidden
  `ResourceArchiveStepEstimateV1` reads its fields instead: the struct is
  `#[non_exhaustive]` now, so a literal no longer compiles and a pattern
  needs `..`. The read charged against `max_read_bytes` is
  `read_bytes + read_back_bytes`.
- Allow for slower debug builds where one boundary settles many resource
  operations (see "Debug builds check more and run slower" above).

Known limits:

- **What the count's and the tally's comparisons catch** (the proposal's
  words, CM Design's): "In every build, a drift that lasts until the count
  (or the tally, below) is dropped or the boundary ends. A drift that a later
  write to the same key corrects within the boundary heals before either
  comparison and is not caught by them: catching it in a release build would
  need the per-operation copy count (or read of every reservation) that the
  running count and the tally exist to avoid. It is caught by the debug
  builds' comparison after every operation of the fast path, and by the unit
  tests' property test, which compares after every step on every seed,
  release-route seeds included".
- **A write the undo log misses** (the proposal's words): "A missed write in
  a release build restores a wrong root. The end-point check makes any missed
  write on a path a debug suite runs fail; a path no suite runs is not
  covered." The fault sweep of the unit tests does not reach batch members,
  consumption batches, production output batches, external participant
  steps, credits, external outflows, losses, rescopes, or capacity and access
  grants; those kinds are covered by the debug end-point check in their
  integration suites only.
- **A tally difference that is not counted** (the proposal's words): "a tally
  that differs but is never dropped, in an attempt that fails before its end
  compares (an operation's error, or the end validation in
  `settle_lifecycle_on`), is neither compared nor counted; the boundary still
  falls back, and no compare is added there." And two hunks have no test:
  "the two plugin hunks of N1 (c), in `settle_resource_lifecycle` (taking a
  kept difference out of the failed attempt's work, and noting it before the
  fallback). Removing the `take()` would pass every test; they were checked
  by reading only."
- **Two copies stay.** A production output batch copies the root once for
  the batch, and the demand-expiry sweep once for the sweep (see "What keeps
  the copy" above).
- **Production still copies its root for each operation.** It is filed as
  G-143, not in this release.
- **A tally still wrong when the fast attempt fails for another reason is
  neither compared nor counted;** the boundary falls back (G-147).
- **The fallback's candidate choice reads the requester index,** as in
  0.33.0, and only a debug build checks that index against a scan. It is
  filed as G-146.
- **Pruned leaves are still estimated.** A pruned leaf is charged its stored
  size plus 700 bytes, and a step that prunes may pass `max_write_bytes`.
- **Pruning can read uncharged pages.** When `LookupEdit::delete` checks
  whether a page can collapse, it may read unchanged siblings after the
  charge is fixed. The enqueue check can read them again, even if the
  pages ultimately stay separate.
- **Enqueue reads.** Excluding those sibling reads, an unforced step obeys
  `enqueue read ≤ read_bytes + read_back_bytes ≤ limit + declined`. A
  forced step can exceed the limit by the unit it needs to make progress.
- **Rejected passes cost 5–7% more than in 0.33.0.** The undo log and
  running counts add work. With archive history, boundaries of 256, 512
  and 2,048 rejected passes took 13.0, 26.5 and 105.2 ms on 0.34.0,
  up from 12.4, 24.8 and 99.1 ms. At CM's scale of at most two rejected
  passes per boundary, that is about 0.1 ms per boundary.
- **Monthly throughput.** Carry-heavy months fit about 10–22% fewer
  filter keys than in 0.32.0 because verification reads now count against
  the 8 MiB read budget. Little-carry months are unchanged. No format or
  semantic hash changes. The search used `suggested()`, daily boundaries,
  two ordinary commits per month and at most 28 steps. Each pair below
  gives the largest tested fit and the first miss. The advance and prune
  pass must both finish within the month. `N` counts leaving records.

  | Carried records | Half outcomes, fit / miss | All outcomes, fit / miss |
  | --- | ---: | ---: |
  | Little carry | 9,280 / 10,440 | 11,970 / 13,300 |
  | `N` | 5,760 / 6,400 | 8,100 / 9,000 |
  | `3.5N` | 2,100 / 2,400 | 3,605 / 4,120 |

- **Pricing a key copies its leaf group.** The prepare prices a key against a
  copy of its lookup leaf group, so a young index with a large selection, where
  one group holds hundreds of entries, prices slowly. A mature index keeps
  groups at about ten entries.
- **The other hardening items of 0.32.0 are not in this release:** commit
  directories are bounded in count, not yet in bytes, and
  `ResourceLimitsV1::MAX_HOT_RECORD_BYTES` (64 KiB) is declared but not
  enforced.
- The known limits of 0.33.0 stand, except "Accepted passes are not yet
  linear": the copy and the encode that limit names are gone (G-144), and the
  growth is reported above for 512 to 2,048 accepted passes.

Version 0.33.0 is a pre-1.0 minor release with three packages, each described
below under its own lead. One answers the downstream gap row G-141: the
production restore validators take any run handle. Two come from the
measurements 0.32.0 left owed: per-boundary scope caches for the resource
archive's lookups (W1, with step 3 of G-142), and a faster resource lifecycle
settle (downstream gap G-142): in one boundary, the time for refused passes is
linear in their number, and accepted passes are faster but not yet linear. No
format number moves and no plugin moves its semantic hash. As with any version
change, the engine version in every checkpoint hash changes, first-party
plugins that take their plugin version from the crate version report a new
one, and the exact engine-version check rejects 0.32.0 saves. The release is
source-incompatible in one place: `CanwuRun` gains nine required methods, so a
type outside the workspace that implements the trait adds them (see "The
source-incompatible changes" below). So pin `=0.33.0` and write fresh saves;
nothing written by 0.32.0 loads.

Each package has a proposal under `docs/proposals`. The proposal, this entry,
and the rustdoc of the new items are the contract:

- The production restore validators on any run handle (`canwu-production`,
  `canwu-api`, `canwu-sim`: downstream gap G-141;
  `production-validators-any-run.md`, and the G-141 paragraph of
  `continuation-checkpoint.md`).
- Per-boundary scope caches in the resource archive (`canwu-resource`,
  `canwu-sim`: W1 and step 3 of G-142; §6 of `resource-archive-horizon.md`).
- A linear resource lifecycle settle (`canwu-resource`, `canwu-sim`,
  `canwu-api`: downstream gap G-142; `resource-lifecycle-settle-linear.md`).

Formats and hashes. Nothing in this table changes; each row says why:

| Item | 0.32.0 | 0.33.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation checkpoint formats | 9, 9, 6, 7, 5 | 9, 9, 6, 7, 5 | unchanged; the engine version in every checkpoint hash changes, as with any version change |
| Plugin descriptor (every plugin) | — | — | unchanged: `SimulationPlugin::validate_activation_in` is a provided method, and no plugin registers a new system, schema, stream, or event |
| `canwu-production` plugin | version `0.32.0` (the crate version); `PRODUCTION_SEMANTIC_HASH` `3aee66c4…570d` | version `0.33.0`; `PRODUCTION_SEMANTIC_HASH` `3aee66c497f9ab6486a98965c9a2ef4ab0d805c8a30a3c12fd747672f96d570d` | no format number moves and the hash line is unchanged: the validators run outside every boundary, and the activation refusals (below) are load-time checks, so no boundary settles differently |
| `canwu-resource` plugin | version `0.32.0` (the crate version); `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b80…f725` | version `0.33.0`; `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b802c143b0c9e200a50039259cdc7b02f9a6ff3759a4404b56d9836f725` | no format number moves and the hash line is unchanged: the scope caches and the linear settle give the same answers, recorded results, digests, and record bytes for the same inputs; the settle's check mode and requester index are never persisted and compare equal to any other value |
| `canwu-economy-reference` and `canwu-force-supply-reference` plugins | version `0.32.0` (the crate version); `ECONOMY_SEMANTIC_HASH` `c1b679b5…e508`; `FORCE_SUPPLY_SEMANTIC_HASH` `f0173595…8b31` | version `0.33.0`; both hashes unchanged | no code of either crate changes |
| Resource archive blob format, and the lookup page and filter page encodings | blob format 1 | blob format 1 | unchanged; a scope holds decoded pages in memory only |
| `ErrorCode` | — | — | no new variant: production's three activation refusals are `InvalidDomainRecord` with their own messages |

Plugin semantic hashes. No hash line changes in 0.33.0, so the four 0.32.0
values stand and a host moves no semantic-hash pin. A semantic hash moves when
handler behaviour changes. In this release no handler settles a boundary
differently: the production validators and its activation check accept or
refuse a load and write nothing, and the resource changes are a cache and a
faster route to the same proposal, which the differential tests compare byte
for byte with the 0.32.0 route. The rule, written down in this release (the
`SimulationPlugin::semantic_hash` rustdoc and both extension pages): a change
to what a load, activation or restore accepts, which writes no state and
changes no settled result, does not move a semantic hash; it is recorded in the
release notes and the plugin's validation docs. Production's three activation
refusals are such a change; they are listed with their messages below.

Plugin versions. A plugin whose version is its crate version reports `0.33.0`:
`canwu-correspondence`, `canwu-culture` (both plugins),
`canwu-history-research`, `canwu-information`, `canwu-law`, `canwu-movement`,
`canwu-production`, `canwu-resource`, `canwu-society`, `canwu-technology`,
`canwu-economy-reference` (the plugin and its evidence plugin), and
`canwu-force-supply-reference`. The fixed versions do not move: `canwu-fiscal`
`0.8.0-experimental`, `canwu-military` `0.31.0`, the Ming fiscal adapter `2`,
and the reference world `1`. So every checkpoint hash of a run that registers
a crate-versioned plugin changes, as at every release.

**The production restore validators on any run handle (`canwu-production`,
`canwu-api`, `canwu-sim`: downstream gap G-141).** A host that restores a save
into a `CompactedCanwu` can now run the production check on it, with the
answer the live run gives.

- **Either handle.** `validate_production_runtime` and
  `validate_production_runtime_with_archives` are generic over
  `H: canwu_api::CanwuRun + ?Sized`, so they take `&Canwu`, `&CompactedCanwu`,
  or `&dyn CanwuRun`. From the same stores, a save gets the same answer on the
  live run and on the compact run restored from its continuation checkpoint:
  the root's own state, both archives, and the cited bodies the root declares
  payload-required are checked alike. There is no `&Canwu` twin. A caller that
  passes `&Canwu` compiles unchanged.
- **Nine reads on `CanwuRun`.** The trait gains nine required methods, each
  the method of the same name on both handles: `domain_record_version`,
  `knowledge`, `boundaries`, `command_attempts`, `random_draws`,
  `decision_ticket`, `decision_trace`, `continuation_base`, and
  `evidence_exists`. `boundaries`, `command_attempts`, and `random_draws`
  return every record on a run that has never sealed, been restored from a
  continuation checkpoint, or released its evidence, and the retained tail
  otherwise. `Canwu` gains an inherent `continuation_base`, always `None`;
  both handles read `Simulation::continuation_base`, which is new and public.
  Every one of the nine is a trusted-host read; none reaches an actor.
- **The history cut.** A handle's history cut is the end of its last seal,
  else its continuation base. A `Canwu` has none, so it checks every receipt
  in full, as before.
- **Decision receipts.** A receipt's command attempt is checked with
  `evidence_exists(&EvidenceRef::CommandAttempt(id))`, which answers from the
  run's counters: an attempt behind the cut exists, and an ID never issued (0,
  or one at or above the next counter) is refused on either handle. On a run
  that holds its history this is the answer the journal scan gave.
- **Incident receipts.** A receipt evaluated after the cut is checked in full
  against the draw journal and the boundary that wrote its source version.
  That version is always written by the receipt's own evaluation boundary, so
  both are retained. A receipt evaluated at or behind the cut skips the draw
  match and the source lookup, because those records are gone. After a
  continuation restore, the continuation hash that
  `CompactedCanwu::from_continuation_checkpoint_verified` compared covers its
  bytes. After a seal or a release, the production boundary that wrote it
  built it from its own draws, so only a re-validation is skipped.
- **Activation with the run in view (`canwu-sim`, re-exported by
  `canwu-api`).** `SimulationPlugin` gains the provided method
  `validate_activation_in(records, &PluginActivationContext)`. The kernel
  calls it, not `validate_activation`, at every activation: a run's creation
  from its initial scenario and the start of an exact replay (both with no
  committed boundary), a snapshot or checkpoint-and-journal rehydration, and
  a continuation restore. Its default runs `validate_activation`, so every
  other plugin behaves as before. `PluginActivationContext` reads `plugin`,
  `committed_boundary_count`, `boundary_is_retained`,
  `record_version_written_by`, and `random_draws_of`, each limited to the
  activating plugin's own records and random streams, and each read from
  committed, persisted evidence, so a live run and its compact restore answer
  alike. **A plugin that delegates to another must forward
  `validate_activation_in` as well** (see `KnowledgeReservedPlugin`): a
  wrapper that forwards only `validate_activation` silently drops the inner
  plugin's context checks.
- **Production's activation refusals.** `canwu-production` overrides
  `validate_activation_in`. Beside the checks it already made, it refuses an
  incident receipt with `InvalidDomainRecord` and one of three messages:
  - "production activation holds an incident receipt that no committed
    boundary evaluated": the receipt's evaluation boundary is above the run's
    committed boundary count. The count is 0 on an initial scenario, so a
    receipt seeded there never forms a run.
  - "production activation holds an incident receipt whose source version its
    evaluation boundary did not write": the evaluation boundary is retained,
    and it did not write the source version the receipt cites with the digest
    the receipt records.
  - "production activation holds an incident receipt whose draws its
    evaluation boundary did not make": the evaluation boundary is retained,
    and the receipt's trigger and severity samples are not among that
    boundary's draws on production's streams.

  A receipt whose boundary is committed but not retained (behind a seal, a
  release, or a continuation base) is not re-read at activation. A valid
  save is refused by none of the three: a receipt commits atomically with its
  evaluation boundary, which writes its source version and makes its draws.
- **New API, `canwu-api` (from `canwu-sim`).** The nine `CanwuRun` methods;
  `Canwu::continuation_base`; `PluginActivationContext`;
  `SimulationPlugin::validate_activation_in`. `canwu-sim` also gains
  `Simulation::continuation_base`.

**Per-boundary scope caches in the resource archive (`canwu-resource`,
`canwu-sim`: W1 and step 3 of G-142).** 0.32.0 read the filter root once in
each boundary and everything else once for each key. A scope now also keeps
what its lookups read, so the duplicate checks of one boundary stop decoding
the same pages again.

- **What a scope holds.** For each filter root, a linked tree of the decoded
  interior filter pages its walks visited, at most 65,536 for one root; filter
  leaves stay on the shared object cache. For each head directory, the
  directory and the authenticated lookup pages its lookups read, leaves
  included, at most 8,192 for one directory. Blobs are never held: a key found
  in the window reads its blob each time.
- **The cap.** One byte budget bounds everything a scope holds: 32 MiB in
  all. Past the total or either count, a tree links nothing more and a window
  holds no more pages, and the lookup takes the uncached path with the same
  answer.
- **One scope, and its end.** A scope is one boundary (every phase, every
  plugin's system view, and the archive pin participants), one command
  admission, or one detached view. Everything a scope holds is dropped on
  every exit: the normal end, a failed boundary, a rejected packet, and an
  unwind. So at most one boundary scope is alive at a time, beside a command
  admission's or a detached view's.
- **Unchanged.** Answers, state, formats, hashes, and recorded results. Each
  lookup still takes its filter root and head directory ids from the state it
  reads, every held object is content-addressed and was authenticated before
  it was held, and an archive commit, close, prune, or carry inside the
  boundary makes new ids, so a lookup after the change reads the new
  directory or root.
- **Store reads are the same or fewer.** A scope reads each root and each
  directory it looks up once, and every page it holds at most once, where
  0.32.0 read the directory and one lookup page a level for every key. Across
  boundaries the shared object cache is left as 0.32.0 left it, whatever it
  evicts in the middle of a boundary: its entries, reference bits, and
  re-insertions are the same. `ArchiveObjectCache::interior_sweeps` (new)
  counts the entries eviction takes from the interior tier, and a held page
  touches the cache again only when that count has moved since its last
  contact. This is exact for one thread; with forks on other threads sharing
  the cache it holds up to interleaving.
- **Hidden diagnostics.** `canwu-resource` exports `#[doc(hidden)]` items for
  the performance harness and the extension's tests, with a scope type of
  their own (`ResourceArchiveDiagnosticScope`, made for one run's cache
  handle): `diagnostic_resource_archive_filter_lookup`,
  `diagnostic_resource_duplicate_check`, their `_capped` forms,
  `diagnostic_resource_archive_scope_bytes`, and
  `diagnostic_reset_resource_archive_scope_peak`. They run the boundary's own
  lookup code and change no run state. They are not a supported API.
- **Measured** (release build, quiet machine, `resource-owed-profile`,
  interleaved with 0.32.0 in the same session, median of 5): 2,048 warm
  lookups after the prefill, absent keys, take 2.04 ms at 10^5 filter keys
  (0.32.0: 4.24), 4.39 ms at 5·10^5 (8.10), 7.28 ms at 10^6 (10.80), and
  12.12 ms at 3·10^6 (16.05); a cold pass is within 1.1 % of 0.32.0. The
  duplicate check's archive part takes 2.41 ms per 2,048 keys (0.32.0:
  35.15). A scope held at most 2.9 MB, at 3·10^6 keys.
- **New API.** `ArchiveObjectCache::interior_sweeps` (`canwu-sim`,
  re-exported type). Nothing else public.

**A linear resource lifecycle settle (`canwu-resource`, `canwu-sim`,
`canwu-api`: downstream gap G-142).** In 0.32.0 one boundary that settled N
resource passes took time that grew as N², because every operation copied,
validated, and encoded a working root that held every record the boundary had
settled so far. Measured on 0.32.0 in a release build: 130 ms at 256 rejected
passes, 483 ms at 512, 1.9 s at 1,024, and 7.7 s at 2,048; with every pass
accepted, 0.75, 2.2, 7.2, and 26.4 s.

- **Settled records move aside.** After each packet that is not archive
  maintenance, the hot terminal records it left as archive candidates move
  out of the working root. A later packet of the same boundary that reads one
  takes it back under the attach rules, exactly as it reads a record settled
  in an earlier boundary.
- **Limits per operation, the whole validation once.** Each operation checks
  the limits only: the limits themselves and the archive horizon, the record
  counts, the access grant bound, the holder capacity, the hot terminal
  budgets, the run budget and its totals, the lease and participant books,
  and the byte cap. A `NoRoom(RootLimit)` is decided exactly as before. The
  whole validation of the root runs once in each boundary, at its end, after
  every record moved aside has been taken back. Debug builds also run the
  whole validation after every operation, as 0.32.0 did.
- **A per-requester demand index.** An allocation pass reads its requester's
  demands from an index the settlement builds when it starts, in place of a
  walk of every due demand. The index is never persisted; a root that a host
  decodes or assembles has none and scans as before.
- **The fallback.** When the fast attempt fails in any way, the plugin
  settles the boundary again from its start state on the per-operation path:
  the whole validation after every operation and nothing moved aside. That
  settlement's result is the boundary's. Its failure names the first step
  that broke an invariant: "resource operation `<key>` broke a resource
  invariant: …", or "the demand-expiry sweep broke a resource invariant: …",
  or "the production output batch led by `<first key>` broke a resource
  invariant: …". The per-operation path is production code, behind no `cfg`,
  and it reads only the view and the admitted packets, so a replay falls back
  the same way. Valid input never falls back. A fallback whose settlement
  proposes means that the fast path diverged from the per-operation path,
  which is a bug in the fast path: debug builds panic on it, and a release
  build keeps the per-operation result and records `failure: None`.
- **Plugin host diagnostics (`canwu-sim`, re-exported by `canwu-api`).** A
  boundary system or an event-driven system leaves the run's host a
  diagnostic with `SimulationView::record_host_diagnostic(name, detail)`. The
  runtime takes what a handler recorded into the run when the handler
  returns, whether it returns `Ok` or `Err`, so a failed boundary keeps it.
  Any other view (a command handler, a callback, a query, a maintenance
  participant) drops it and returns `false`. The host reads them with
  `plugin_host_diagnostics()` on `Canwu` and `CompactedCanwu`:
  `PluginHostDiagnostics` gives `count(plugin, name)`, `total`, `is_empty`,
  `recent`, `dropped`, and `uncounted`, and each `PluginHostDiagnostic` its
  kind, phase, boundary, time, plugin, system, name, and detail. They are
  host context beside the run's state, like boundary profiles: not state,
  evidence, or part of a hash, read by no handler, **not saved, and empty in
  a new, restored, or forked run**; `Canwu::into_compacted` keeps them. What a
  run records is a function of its input, so an exact replay records the same
  again.
- **The caps.** A run counts at most 256 distinct (plugin, name) keys
  (`MAX_PLUGIN_HOST_DIAGNOSTIC_KEYS`), keeps the latest 64 diagnostics whole
  and takes at most 64 from one handler call
  (`MAX_RETAINED_PLUGIN_HOST_DIAGNOSTICS`), and cuts a name at 128 bytes
  (`MAX_PLUGIN_HOST_DIAGNOSTIC_NAME_BYTES`) and a detail at 64 KiB
  (`MAX_PLUGIN_HOST_DIAGNOSTIC_DETAIL_BYTES`), each at a character boundary.
  A diagnostic refused at the key cap or the per-call cap is counted in
  `uncounted()`: it is in `total()`, in no count, and not in `recent()`.
- **The resource fallback's diagnostic.** Every fallback leaves the
  diagnostic `canwu.resource.settle_fallback.v1`
  (`RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`), whose detail is a
  `ResourceSettleFallback` in JSON: `boundary_id`, `at`, `fast_attempt` (how
  the fast attempt failed, which differs between a debug and a release
  build), and `failure` (the boundary's error, or `None` when the fallback
  settled). `resource_settle_fallback_count(diagnostics)` counts the run's
  fallbacks and `resource_settle_fallbacks(diagnostics)` decodes those among
  the kept diagnostics. The count reads only the resource plugin's own key,
  so another plugin that records the same name cannot raise it, and it is
  exact while `uncounted()` is 0.
- **Unchanged.** Authoritative state, every persisted format, the semantic
  hash, and the recorded results: outcomes, skip, deferral, and settlement
  events, outcome and record digests, and the bytes of every written record
  are the same for the same inputs. The extension's unit tests settle the
  same runs on 0.32.0's route, on the fast path, and on the fallback forced
  on valid input, and require byte-identical receipts, head and state hashes,
  root encodings, outcomes, skips, and events.
- **Measured** (release build, quiet machine, `resource-settle-bench`, archive
  history on, median of 5 samples, 0.32.0 → 0.33.0): rejected passes 430 → 24
  ms at 512 and 6.8 s → 96 ms at 2,048, in step with their number; accepted
  passes 1.22 s → 0.63 s at 512 and 19.9 s → 10.1 s at 2,048. The fallback
  count was 0 on every sample.
- **New API, `canwu-api` (from `canwu-sim`).** `PluginHostDiagnostic`,
  `PluginHostDiagnostics`, `MAX_RETAINED_PLUGIN_HOST_DIAGNOSTICS`,
  `MAX_PLUGIN_HOST_DIAGNOSTIC_KEYS`, `MAX_PLUGIN_HOST_DIAGNOSTIC_NAME_BYTES`,
  `MAX_PLUGIN_HOST_DIAGNOSTIC_DETAIL_BYTES`,
  `SimulationView::record_host_diagnostic`, and `plugin_host_diagnostics` on
  `Canwu` and `CompactedCanwu` (inherent, not on `CanwuRun`). `canwu-sim` has
  the same reader on `Simulation` and `CompactedSimulation`.
- **New API, `canwu-resource`.** `RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`,
  `ResourceSettleFallback` (with `from_diagnostic`),
  `resource_settle_fallback_count`, and `resource_settle_fallbacks`.

The source-incompatible changes:

- `CanwuRun` gains nine required methods: `domain_record_version`,
  `knowledge`, `boundaries`, `command_attempts`, `random_draws`,
  `decision_ticket`, `decision_trace`, `continuation_base`, and
  `evidence_exists`. A type outside the workspace that implements the trait
  adds them, each forwarding to the handle it wraps. Nothing else breaks a
  build: no public item is removed, no public struct gains a field, and no
  enum gains a variant.

Upgrade notes:

- **Pin `=0.33.0`** for `canwu-api` and every extension, and write fresh saves
  with 0.33.0. There is no migration: the exact engine-version check refuses
  every 0.32.0 save, and a run that registers a crate-versioned plugin would
  also be refused by that plugin's version. Keep the 0.32.0 engine to read
  0.32.0 data. No semantic-hash pin moves.
- A type of your own that implements `CanwuRun` adds the nine methods.
- **A plugin of your own that wraps another plugin forwards
  `validate_activation_in`**, or the inner plugin's activation refusals are
  dropped without an error.
- Do not seed `incident_receipts` in a production root of an initial
  scenario: activation refuses it.
- Run `validate_production_runtime_with_archives` (or
  `validate_production_runtime` on a root with no archive) on the handle you
  restore into. Restore a continuation checkpoint through
  `CompactedCanwu::from_continuation_checkpoint_verified` or its JSON form,
  and validate a full-history restore before its first seal (see "Known
  limits").
- Read `resource_settle_fallback_count(run.plugin_host_diagnostics())` and
  `run.plugin_host_diagnostics().uncounted()`. Both are 0 on valid input. A
  fallback count above 0 is an engine fault to report. `uncounted()` above 0
  means some plugin recorded past a cap; if no plugin of yours records
  diagnostics, that is an engine fault too. The diagnostics are not saved
  and a fork or a restored run starts with none, so a host that checks a
  whole session adds up the counts of every run it held: read a run's counts
  before dropping or replacing it, and read each fork's as well.
- Allow for the scope caches in a memory budget: up to 32 MiB for each live
  scope, on top of the archive object cache (128 MiB by default).

Known limits:

- **An unverified continuation restore.** A pre-cut incident receipt behind a
  continuation base is trusted on the strength of the continuation hash. A
  host that restores through the unverified
  `from_continuation_checkpoint_with_plugins` gets the checkpoint's own
  embedded hash, which detects corruption only, so a deliberately re-hashed
  receipt there is caught only by the state's own commitments.
- **Receipts whose boundary is not retained.** Activation re-reads a receipt
  only when its evaluation boundary is retained. A continuation restore
  retains no boundary, so there it checks the count only and relies on the
  continuation hash; the unverified-restore limit above applies to those
  receipts. A full-history restore (a snapshot, or a checkpoint and journal)
  retains every boundary, so its receipts' count, source, and draws are all
  checked at activation; anything else in it is checked by
  `validate_production_runtime`, which a host should run before the restored
  run's first seal.
- **A repaired break, in release builds only.** In a release build, a broken
  resource invariant that a later operation of the same boundary repairs
  commits only if no operation from the break up to the repair fails its
  limit check (a limit reached, or a break among the invariants that check
  reads). If one does, that operation's whole validation reports the break,
  the fast attempt ends, and the fallback fails the boundary naming the
  operation that broke the invariant. If none does, the boundary commits the
  repaired root, which passes its end validation; the operations in between
  settled on a broken root, and nothing records that the break happened.
  0.32.0 fails the boundary at the breaking operation in both cases. Debug
  builds fail it in both cases too: at that operation when the root with
  records moved aside shows the break, and otherwise through the debug
  whole-root comparison, as a `PluginPanicked` failure that names no
  operation. Such a break is an engine bug, not input a host can send.
- **A page the store lost in the middle of a boundary.** A scope's held
  objects (a filter root, interior filter pages, a head directory, and lookup
  pages) answer for the rest of that scope after the attached store has lost
  or corrupted them, where 0.32.0 failed the scope's next lookup; only the
  next scope's read fails. If the shared cache has also evicted such an
  interior filter page in the same boundary, the scope's next held visit puts
  it back from the scope, so later boundaries answer it from the cache until
  it is evicted again, where 0.32.0 failed the boundary at that visit. The
  cache's insert contract still holds, since this attachment's provider
  served the page. A sweep never deletes a reachable page, so this needs real
  store damage. The answer given is the one the intact store would give.
- A decision receipt that names another issued command attempt passes the
  existence check, as it did before: the check asks only that the attempt
  exists.
- `validate_production_observation_witness` still takes `&Canwu`.
- The continuation gate's `gate_restore_continuation` (feature
  `continuation-gate`, `#[doc(hidden)]`) adopts the source run's registry and
  skips activation, as it always has. Applications never enable it.
- Accepted passes are not yet linear. Each operation still copies the live
  root for its rollback and encodes it for the byte cap, so an accepted pass
  keeps a cost that grows with the open demands and live records. Replacing
  the copy with an undo log (each operation keeps the prior values of what it
  changes and restores them on failure) and the encoding with a running byte
  count removes it; that is G-144, planned for 0.34.0, with no change to the
  public API.
- The fallback's diagnostics are a session's, not a save's. A count is exact
  only while `uncounted()` is 0, `recent()` holds the latest 64, and a detail
  cut at 64 KiB no longer parses as JSON.
- A scope's 32 MiB is a bound for each scope, counted by estimate for lookup
  pages. A boundary scope and a command admission's or a detached view's can
  be alive together.

Version 0.32.0 is a pre-1.0 minor release with one package: the resource
archive horizon (`canwu-resource`, `canwu-sim`, `canwu-api`,
`canwu-production`, `canwu-economy-reference`, `canwu-force-supply-reference`:
downstream gap G-140, step B of G-138). Kernel formats are unchanged. The
resource state format moves from 9 to 10, and four plugins move their semantic
hash: `canwu-resource`, `canwu-production`, `canwu-economy-reference`, and
`canwu-force-supply-reference`. As with any version change, the engine version
in every checkpoint hash changes, first-party plugins that take their plugin
version from the crate version report a new one, and the exact engine-version
check rejects 0.31.0 saves. The release is source-incompatible: the two
resource archive lookups return `ResourceArchivedRecordV1` in place of
`Option`, and new public fields break struct literals (see "The
source-incompatible changes" below). So pin `=0.32.0` and write fresh saves;
nothing written by 0.31.0 loads.

**The resource archive horizon (`canwu-resource`, `canwu-sim`, `canwu-api`,
`canwu-production`, `canwu-economy-reference`, `canwu-force-supply-reference`:
downstream gap G-140, step B of G-138).** The proposal
`docs/proposals/resource-archive-horizon.md`, this entry, and the rustdoc of
the new items are the contract.

Formats and hashes that change, with one row for each plugin whose semantic
hash moves:

| Item | 0.31.0 | 0.32.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation checkpoint formats | 9, 9, 6, 7, 5 | 9, 9, 6, 7, 5 | unchanged; the engine version in every checkpoint hash changes, as with any version change |
| Plugin descriptor (every plugin) | — | `archive_pin_owner`, omitted when the plugin owns no archive; `archive_pin_targets`, omitted when empty | part of the persisted and hashed descriptor; `canwu-resource` registers as the owner of `canwu-resource/archive`, and `canwu-production`, `canwu-economy-reference`, and `canwu-force-supply-reference` as participants, on every run, so their descriptors move whether or not the run opts in; a plugin that registers neither encodes byte for byte as in 0.31.0 |
| `canwu-resource` plugin | version `0.31.0` (the crate version); `RESOURCE_STATE_FORMAT_VERSION` 9; `RESOURCE_SEMANTIC_HASH` `d4e29955…9b9b` | version `0.32.0`; `RESOURCE_STATE_FORMAT_VERSION` 10; `RESOURCE_SEMANTIC_HASH` `0bc05b802c143b0c9e200a50039259cdc7b02f9a6ff3759a4404b56d9836f725` | state format 10 for the archive horizon: `ResourceLimitsV1::archive_horizon`, `ResourceState::archive_horizon`, the maintenance receipt's dating fields, the lookup entry's commit revision `r`, and the directory's `horizon` and `carried`, each omitted while absent; a format-9 root is refused with `InvalidDomainRecord` ("resource runtime format version is unsupported"); filter pages are a new archive namespace, `canwu.resource.archive.horizon-filter-page`; the archive blob format (1) is unchanged |
| `canwu-production` plugin | version `0.31.0` (the crate version); `PRODUCTION_SEMANTIC_HASH` `ca46aef3…753c` | version `0.32.0`; `PRODUCTION_SEMANTIC_HASH` `3aee66c497f9ab6486a98965c9a2ef4ab0d805c8a30a3c12fd747672f96d570d` | no format number moves; the hash line gains the pins and the answers behind the cut |
| `canwu-economy-reference` plugin | version `0.31.0` (the crate version); `ECONOMY_SEMANTIC_HASH` `03636779…420a` | version `0.32.0`; `ECONOMY_SEMANTIC_HASH` `c1b679b5bf2a567b9b9ec5831076e7ba9d577895dcb4f77f5e5b7a46dea0e508` | the hash line gains the pins and the refusal of an operation key whose outcome is archived behind the line; its projection hash follows it |
| `canwu-force-supply-reference` plugin | version `0.31.0` (the crate version); `FORCE_SUPPLY_SEMANTIC_HASH` `002a18a5…7c67` | version `0.32.0`; `FORCE_SUPPLY_SEMANTIC_HASH` `f01735953000cc0b78390cb25dd9a896a3fe55f96594e3e427d107dd221c8b31` | the hash line gains the pins and the restore refusal behind the cut |
| `ErrorCode` | — | `InvalidInput` (`invalid_input`) | a host read that names something the run does not have, such as an archive no active plugin owns; additive |

Plugin semantic hashes (BLAKE3, lowercase hex, of one line, with one space
after each comma and colon). Each line is its 0.31.0 line with a clause
appended:

- `canwu-resource`: `d4e29955…9b9b` →
  `0bc05b802c143b0c9e200a50039259cdc7b02f9a6ff3759a4404b56d9836f725`. The
  clause, after "released members name": `, a root with the archive horizon
  limit dates each applied commit in its receipt and keeps a commit revision
  on each lookup entry, a horizon step draws an aged line that refuses new
  holdings behind it, carries the pinned records behind its target cut forward
  in budgeted chunks from a carry set it keeps in its state and reconciles
  with the pins in every boundary while the advance is open, builds a filter
  of the cut outcomes and losses, prunes stale index entries in budget, and at
  its close moves the cut and the filter together after checking every pin
  against the kept carry set before the commit, and a lookup behind the cut
  answers from that filter`.
- `canwu-production`: `ca46aef3…753c` →
  `3aee66c497f9ab6486a98965c9a2ef4ab0d805c8a30a3c12fd747672f96d570d`. The
  clause, after "while the horizon limit is set": `, it pins the archived
  resource records its executions and projects read for the resource archive
  horizon, treats an output key behind its cut as held, refuses at restore an
  exact resource record behind the cut, and accepts a continuation witness
  behind the cut by its record count`.
- `canwu-economy-reference`: `03636779…420a` →
  `c1b679b5bf2a567b9b9ec5831076e7ba9d577895dcb4f77f5e5b7a46dea0e508`. The
  clause, after "run budget digest of its header": `, it pins the archived
  resource outcome of each consumption intent it holds for the resource
  archive horizon, refuses a consumption intent whose operation key's outcome
  is archived behind the line and reads a resource record behind its cut as
  missing`.
- `canwu-force-supply-reference`: `002a18a5…7c67` →
  `f01735953000cc0b78390cb25dd9a896a3fe55f96594e3e427d107dd221c8b31`. The
  clause, after "acknowledged from its terminal record": `, it pins the
  archived resource records its intents, unanswered externalities and terminal
  receipts read for the resource archive horizon and refuses at restore a
  cited resource outcome behind its cut`.

Plugin versions. A plugin whose version is its crate version reports `0.32.0`:
`canwu-correspondence`, `canwu-culture` (both plugins),
`canwu-history-research`, `canwu-information`, `canwu-law`, `canwu-movement`,
`canwu-production`, `canwu-resource`, `canwu-society`, `canwu-technology`,
`canwu-economy-reference` (the plugin and its evidence plugin), and
`canwu-force-supply-reference`. The fixed versions do not move: `canwu-fiscal`
`0.8.0-experimental`, `canwu-military` `0.31.0`, the Ming fiscal adapter `2`,
and the reference world `1`. So every checkpoint hash of a run that registers
a crate-versioned plugin changes, as at every release.

- **Opt in.** `ResourceLimitsV1::archive_horizon`
  (`ResourceArchiveHorizonLimitsV1 { min_age }`), fixed at activation, so only
  a run activated with the limit gets a horizon. Without it no key is added to
  any resource encoding. The engine creates the root's horizon state
  (`ResourceState::archive_horizon`) at the first commit applied under the
  limit. A root that carries horizon state is accepted at activation and at
  every load when the state is consistent, and refused with
  `InvalidDomainRecord` when it is not; a prune cursor that is not a key
  digest is one such case.
- **Dating.** A commit applied under the limit is dated in its maintenance
  receipt (`revision`, `applied_at`, `head_record_count`), and every lookup
  entry it writes carries its commit revision `r`. A chain from before the
  limit ages from the first commit applied under it.
- **Line and cut.** An advance opens by drawing the refusal line at the oldest
  commit dated at or after `now − min_age`. The host chooses the target cut
  when the advance opens: the cut in force, or any applied revision after it
  up to the previous advance's line, which is the default. The first advance
  cuts nothing. The cut moves when the advance closes.
- **The archive pin hook (`canwu-sim`, re-exported by `canwu-api`).**
  `PluginRegistrar::register_archive_pin_owner` and
  `register_archive_pin_participant`, `SimulationView::archive_pins` for the
  owner, and `Canwu::archive_pins` and `CompactedCanwu::archive_pins` for the
  host. An archive name is `<owner plugin>/<suffix>`; resource owns
  `RESOURCE_ARCHIVE_PIN_ARCHIVE` (`canwu-resource/archive`). The plugin whose
  root holds a live object pins every archived key that any plugin reads for
  that object, with `resource_archive_pin_key`. A participant whose archive
  has no registered owner is accepted and never called;
  `unowned_archive_pin_targets` lists such targets. A system or command that
  first holds an already archived record checks
  `resource_archive_pin_admissible_in_view`, and a refusal is that operation's
  recorded refusal.
- **Horizon steps.** Every horizon commit is a step, the close included:
  `ResourceState::prepare_resource_archive_horizon(candidate_limit, budget,
  open, store, now, cut, &pins)`, then `enqueue_resource_archive`. A step
  takes, in order and each within what the budget has left: the previous
  commit's receipt, a chunk of the carry (pinned records behind the target
  cut, copied into blobs of their own, at most
  `MAX_RESOURCE_ARCHIVE_CARRY_RECORDS`, 16,384), a part of the filter build
  over the records that leave, a part of the prune of index entries behind the
  cut in force (at most `MAX_RESOURCE_ARCHIVE_PRUNE_KEYS`, 16,384), and then
  hot candidates. The step that leaves nothing to carry or build closes the
  advance: the cut and the filter root move together, and a close that moved
  the cut opens a prune pass. Only the close changes a lookup answer. With no
  advance open and `open` false, the prepare gives a prune-only step while a
  pass is open, and `Ok(None)` when nothing is due. A step meets `HandleOpen`
  while the previous commit's retention handle is unacknowledged, so the host
  enqueues that acknowledgement before the next step, and one step settles in
  each boundary.
- **The step budget and the read-overshoot rule.**
  `ResourceArchiveStepBudgetV1` (`max_records`, `max_read_bytes`,
  `max_write_bytes`) is a host choice and never state; the boundary checks the
  room, never the budget. The default is 16,384 records and no byte limits;
  `suggested()` is 1,024 records, 8 MiB read, and 2 MiB written; a byte limit
  is at least `MIN_RESOURCE_ARCHIVE_STEP_BYTES` (1 MiB). The budget is a
  target, not a bound. Each part's first unit is always taken, so that every
  step makes progress, and a step sizes a unit by reading it. A step's reads
  therefore stay within the larger of the limit and what it charged for the
  units it took, plus the one unit it read and then turned down: a source blob
  with the lookup paths of its keys, a leaving record with the commit
  directories and filter pages read to size it, a lookup leaf, or one hot
  candidate's lookup path. Commit directories are bounded in count, not yet
  in bytes (hardening item). A step that took a unit past the limit takes no
  further unit, and a step that turned a unit down reads nothing more. Every
  read is charged exactly, with no estimate per key: the opening's line search
  and pin lookups, blobs, the commit directories a build walks, lookup pages,
  and the filter pages a build's inserts read. Filter-page writes are charged
  as the filter extension counts them, and lookup-path rewrites by estimate.
  (0.34.0 also charges the enqueue's read-back to the read limit and computes
  the lookup rewrite from the index; see the 0.34.0 entry.)
- **In state.** A horizon step that fails a check settles as a stale commit
  with a `ResourceArchiveHorizonRefusalV1` in its receipt, never a failed
  boundary. The close collects the pins and refuses `PinNotCarried` when a
  pinned record behind the target cut was not carried, and `PinsUnavailable`
  when a participant failed. An open advance keeps its carry set
  (`ResourceArchiveCarryV1`) in the root.
- **The lookup answer.** `archived_resource_terminal_record` and
  `archived_resource_operation_outcome` return
  `Result<ResourceArchivedRecordV1<T>, ResourceError>`, which is
  `canwu_api::ArchivedRecordV1` with resource's own payload
  `ResourceArchiveBehindHorizonV1` (`#[non_exhaustive]`): `Filtered {
  request_digest, applied }` for an `Outcome` or `Loss` key behind the cut,
  and `NotInWindow { cut_revision }` for a key of another kind that is not
  found once a cut has applied. `Absent` is exact: no cut has applied, or an
  `Outcome` or `Loss` key is in neither the index nor the filter. Every
  duplicate check answers as before: a reused operation key behind the cut is
  refused, a re-sent request is a no-op, and the lease and loss identity
  checks answer as they did. Payloads behind the cut are gone.
- **Page drops and the drop-cancel contract.** Each step lists
  `superseded_lookup_pages` and `superseded_filter_pages` (staged filter pages
  that a later step of the same advance replaced), under the 0.16.0 rule:
  delete them only after the commit settled as `Applied` and a later durable
  save exists. Pages are content-addressed, so a later commit can write a
  listed page again: a prune that folds a page into its parent lists the
  untouched siblings it folded, and a later split writes them again under the
  same ids. A host that holds page drops across commits must cancel a pending
  drop when a later applied commit writes that page (`lookup_pages`,
  `filter_pages`). Pages of the filter in force that a build replaces are
  listed nowhere; they stay marked until the advance closes, and the next
  sweep removes them. `live_resource_archive_filter_pages` recomputes the
  filter pages a live run reads.
- **Sweep and restore.** 0.31.0's sweep procedure applies.
  `resource_archive_sweep_floor` gives the resource floor under the key
  `RESOURCE_ARCHIVE_FLOOR_KEY` (`canwu-resource/archive`), which never changes
  once released. `ArchiveSweepHandle` converts from
  `&ResourceArchiveRetentionHandleV1`. `check_resource_archive_restore(run,
  store, floor)` reads at most five objects while no advance is open. It
  refuses a save whose cut lies behind the floor, or whose lookup index root
  or filter root left, with `ArchiveBehindHorizon`, and any other missing or
  forged object with `InvalidArchive`. While an advance is open it also
  recomputes the kept carry set and refuses a difference with
  `InvalidDomainRecord`. Under the limit, a host read that meets a missing
  chain object answers `ResourceError::ArchiveBehindHorizon`.
- **The filter cache (`canwu-sim`, re-exported by `canwu-api`).** Each
  attached archive provider has an object cache (`ArchiveObjectCache`, 128 MiB
  by default, `DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES`), shared by forks and never
  serialized. Resource caches filter pages only, never lookup pages,
  directories, or blobs, and it reads the filter root through the store once
  in each boundary. `Canwu::set_archive_object_cache_bytes` sets the cap, and
  `prefill_resource_archive_filter_cache` fills the cache through
  `archive_object_cache()`: it is strict, so a missing or forged page fails
  with `InvalidArchive`, and it changes no digest.
  `audit_resource_archive_horizon_filter` reads the whole filter offline.
- **Growth, as this entry uses it.** The net change in the stored bytes of the
  resource archive namespaces between two consecutive month-end durable saves,
  each taken after that month's sweep. Bytes written and dropped within a
  month are not growth. The extension's tests hold the mean over any 12
  consecutive months after the first moved cut to 5% of the growth before it
  when half the archived records are `Outcome` or `Loss` records and to 6%
  when all are, with 64 bytes counted for each stored object and no month over
  15%. The line assumes an advance every month, a save taken after the prune
  pass has ended, and cuts that remove whole months. Measured in those
  tests: the mean over the worst 12 months was 2.6% with applied
  allocations at 16 passes a day (long-run extrapolation 2.6%), 2.9% when
  half the records are `Outcome` or `Loss` records (2.9%), and 5.2% when
  all are (5.3%); the filter adds about 61 bytes for each key it holds.
- **New API, `canwu-api` (from `canwu-sim`).** `ArchivePin`,
  `ArchivePinHolder`, `ArchivePinSet`, `ArchivePins`,
  `PluginArchivePinParticipant`, `ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX`,
  `ArchiveAttachment`, `ArchiveObjectCache`, `ArchiveObjectCacheHandle`,
  `ArchiveObjectTier`, `ArchiveScopeSlot`,
  `DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES`; on `Canwu` and `CompactedCanwu`,
  `archive_pins`, `unowned_archive_pin_targets`, `archive_object_cache`, and
  `set_archive_object_cache_bytes`; `ErrorCode::InvalidInput`.
- **New API, `canwu-resource`.**
  `ResourceState::prepare_resource_archive_horizon`,
  `resource_archive_horizon`, `resource_archive_filter_root`,
  `resource_archive_sweep_floor`, `resource_archive_floor_key`,
  `check_resource_archive_restore`, `recompute_resource_archive_carry`,
  `prefill_resource_archive_filter_cache`,
  `audit_resource_archive_horizon_filter`,
  `live_resource_archive_filter_pages`, `resource_archive_pin_key`,
  `resource_archive_pin_admissible`,
  `resource_archive_pin_admissible_in_view`, `extend_resource_archive_filter`,
  `resource_archive_filter_entry`; the horizon types of
  `ResourceArchiveHorizonLimitsV1`, `ResourceArchiveHorizonStateV1`,
  `ResourceArchiveHorizonCommitV1`, `ResourceArchiveHorizonRefusalV1`,
  `ResourceArchiveStepBudgetV1`, `ResourceArchiveCarryV1`,
  `ResourceArchivePrefillReportV1`, `ResourceArchiveBehindHorizonV1`, and
  `ResourceArchivedRecordV1`; the filter page types; and
  `ResourceError::ArchiveBehindHorizon`.

The source-incompatible changes:

- `archived_resource_terminal_record` and
  `archived_resource_operation_outcome` return
  `Result<ResourceArchivedRecordV1<…>, ResourceError>`; read `found()` or
  `as_found()` where the code read `Some`.
- Struct literals gain fields: `ResourceLimitsV1::archive_horizon`;
  `PreparedResourceArchiveBatchV1` (`lookup_revision`, `carried`,
  `carried_blobs`, `filter_pages`, `superseded_filter_pages`, `horizon`);
  `VerifiedResourceArchiveCommitV1` (`carried`, `horizon`); the lookup entry's
  `r`; the directory's `horizon` and `carried`; the maintenance receipt's
  dating fields; and `PluginDescriptor` (`archive_pin_owner`,
  `archive_pin_targets`). `ResourceState` gains the public field
  `archive_horizon`.
- `ResourceError` gains `ArchiveBehindHorizon`, so an exhaustive match adds an
  arm.

Upgrade notes:

- **Pin `=0.32.0`** for `canwu-api` and every extension, and write fresh saves
  with 0.32.0. There is no migration: nothing from 0.31.0 loads. The exact
  engine-version check refuses every 0.31.0 save, a format-9 resource root is
  refused by its format number as well, and a run that registers the resource,
  production, economy-reference, or force-supply-reference plugin would also
  be refused by that plugin's identity. Keep the 0.31.0 engine to read 0.31.0
  data.
- Read `archived_resource_terminal_record` and
  `archived_resource_operation_outcome` as `ResourceArchivedRecordV1`, add the
  new fields to struct literals of the types listed above, and add an arm for
  `ResourceError::ArchiveBehindHorizon` to exhaustive matches.

A host that adopts the horizon also does these:

- Set `ResourceLimitsV1::archive_horizon` at activation and write fresh saves.
  A run that does not opt in still needs fresh saves, because the state format
  number and the four plugin identities move.
- Register an archive pin participant for each plugin of the host's own that
  holds a live object for which an archived resource record is read, check a
  first holding of an already archived record with
  `resource_archive_pin_admissible_in_view`, and assert in a test that
  `unowned_archive_pin_targets()` is empty. Evidence the game needs past the
  horizon belongs in the host's own records.
- Run an advance on a fixed cadence (the growth line assumes monthly), one
  step in each boundary, enqueueing the previous step's retention
  acknowledgement first. After the close, run prune-only steps until
  `resource_archive_horizon(run)` shows no prune pass, before the next
  month-end durable save.
- Choose a step budget. The enqueue of a step runs on the caller's thread; a
  step can pass its read limit only as the read-overshoot rule above allows.
- Apply the page drops, and cancel a held drop when a later applied commit
  writes its page.
- Take `resource_archive_sweep_floor` on the durable save's run when the save
  is written and on the live run at sweep time, sweep with the lowest of the
  two merged into the kept store floor, and run
  `check_resource_archive_restore` on every load, then the prefill.

Known limits:

- Only a run activated with the limit gets a horizon, and a root activated
  with an archive already present cannot cut below the first commit applied
  under the limit.
- Payloads behind the cut are gone. Pin completeness is each holder plugin's
  contract: a holder that does not pin a key some plugin reads for its object
  loses the record, and the reader then gets its recorded refusal, or
  `ArchiveBehindHorizon` at restore.
- After a sweep only the latest save lineage restores and no fork is kept
  across it, as in 0.31.0. Exact replay across a sweep is given up.
- The growth line assumes an advance every month within the step throughput
  the proposal states, and a save taken after the prune pass has ended. A
  paused month grows at the rate before the horizon.
- An advance needs at least one boundary for each step. While its steps
  outnumber the boundaries between advances, the cut lags and the window
  grows. Measured at `suggested()` with daily boundaries and two ordinary
  commits a month, a monthly advance and its prune pass end inside the
  month up to about 9,280 filter keys a month when half the leaving records
  are `Outcome` or `Loss` and little is carried, 6,400 with a carry of one
  month's leaving records, and 2,700 with a carry of 3.5 times them. When
  every leaving record is one, the figures are 11,970, 9,000 and 4,635.
  (These are 0.32.0's figures; the 0.34.0 entry restates them with the
  read-back charged.)
- The filter grows with every `Outcome` and `Loss` key that leaves (about 57
  and 41 bytes a key, by the proposal's model).
- The restore check does not find filter damage below the root. The strict
  prefill does, up to the cache's cap, and the offline audit beyond it. A
  filter page below the root that the attached store served earlier still
  answers from the cache after it is lost in the store.
- A misspelled owner plugin name in an archive name looks like an absent
  owner; only the constant and `unowned_archive_pin_targets()` catch it.

Version 0.31.0 is a pre-1.0 minor release with thirteen packages, each
described below under its own lead. Twelve answer downstream gap rows (G-115,
G-121 to G-126, G-129, G-130, and G-136 to G-139; G-126 and G-115 share a
package, and G-138 ships its step A). One fixes an engine fault found in
0.30.0, the production input-leg restore. The release also fixes a second
0.30.0 fault, in the maintenance terminal root after a seal, a release, or a
continuation restore; it has its own lead below. The continuation checkpoint
format moves from 4 to 5. Four plugins move their identity: `canwu-military`
(payload schema 4, plugin version `0.31.0`), `canwu-fiscal` (runtime schema 8,
plugin version `0.8.0-experimental`), `canwu-resource` (state format 9), and
`canwu-production`. The last three change their semantic hash and the military
hash follows its version, so every checkpoint hash of a run that registers one
of them changes. The snapshot, commitment, checkpoint/evidence-journal, and
paged-checkpoint formats stay. The release is source-incompatible: new public
fields break struct literals, `InterceptMode` and `FiscalAction` each gain a
variant, and the production and fiscal archive lookups return
`ArchivedRecordV1` in place of `Option` (see "The source-incompatible changes"
below). So pin `=0.31.0` and write fresh saves; nothing written by 0.30.0
loads.

Each package has a proposal under `docs/proposals`. The proposal, this entry,
and the rustdoc of the new items are the contract:

- The decision archive through `canwu-api` (`canwu-api`, `canwu-sim`,
  `canwu-decision`: downstream gap G-136; `decision-archive-api.md`).
- A crossing's running interception sum and its own wave size
  (`canwu-military`: downstream gaps G-126 and G-115;
  `crossing-running-sum-and-wave-capacity.md`).
- A fiscal scope installed at runtime (`canwu-fiscal`: downstream gap G-124;
  `fiscal-runtime-scope-install.md`).
- A resource-root re-attach that costs what changed (`canwu-resource`:
  downstream gap G-139; `resource-reattach-by-changed-buckets.md`).
- A bounded route search and a one-to-many reach (`canwu-routing`: downstream
  gap G-123; `routing-bounded-search-and-reach.md`).
- The knowledge arrivals read (`canwu-knowledge`, `canwu-sim`, `canwu-api`:
  downstream gap G-130; `knowledge-arrivals-read.md`).
- The record change index (`canwu-sim`, `canwu-api`: downstream gap G-129;
  `domain-record-change-index.md`).
- The production input-leg archive fallback (`canwu-production`: an engine
  fix; `production-input-leg-archive-fallback.md`).
- Decisions of several issuers admitted in one boundary (`canwu-sim`,
  `canwu-api`: downstream gap G-121; `fiscal-rounds-across-issuers.md`).
- One completion lease for several operations (`canwu-resource`: downstream
  gap G-125; `resource-multi-operation-lease.md`).
- A demand that expires at its instant without an allocation pass
  (`canwu-resource`: downstream gap G-122;
  `resource-demand-expiry-at-instant.md`).
- Watermarked record identities (`canwu-sim`, `canwu-api`: downstream gap
  G-137; `deleted-record-watermarks.md`).
- Production and fiscal archive horizons (`canwu-api`, `canwu-production`,
  `canwu-fiscal`, `canwu-sim`, `canwu-decision`: downstream gap G-138, step A;
  `archive-horizon.md`).

Formats and hashes that change, with one row for each plugin whose identity
moves:

| Item | 0.30.0 | 0.31.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, and paged-checkpoint formats; state revision, admission cursor, and exact replay formats | 9, 9, 6, 7; 3, 3, 3 | 9, 9, 6, 7; 3, 3, 3 | unchanged; the engine version in every checkpoint hash changes, as with any version change |
| Continuation checkpoint format (`CONTINUATION_CHECKPOINT_FORMAT_VERSION`) | 4 | 5 | the new field `ContinuationCheckpoint::record_changes` carries the record change index (G-129), and the new field `ContinuationCheckpoint::maintenance_root` carries the maintenance terminal root of the last boundary, omitted when the run has settled no owner-authorized maintenance (the maintenance-root fix, below); a 0.30.0 continuation checkpoint is refused by its format number; a run that does not opt in and that settled no maintenance writes a checkpoint that differs only in `format_version` |
| Run configuration (format 2) | — | `record_change_window`, omitted at 0 | a run that does not opt in writes the same snapshot bytes as before (G-129) |
| Plugin descriptor (every plugin) | — | `DomainRecordSchema::identity_reuse`, omitted when `Refused`; `BoundarySystemContract::creates` and `BoundarySystemContract::record_change_reads`, each omitted when empty | part of the persisted and hashed descriptor, so of the run's identity; a schema or contract that uses none encodes byte for byte as in 0.30.0 (G-137, G-129) |
| `canwu-resource` plugin | version `0.30.0` (the crate version); `RESOURCE_STATE_FORMAT_VERSION` 8; `RESOURCE_SEMANTIC_HASH` `b80ec39c…8dee` | version `0.31.0`; `RESOURCE_STATE_FORMAT_VERSION` 9; `RESOURCE_SEMANTIC_HASH` `d4e29955e8b7dc765986c0fbf8f020d562f2d7a3f1c197f2827a6b1cb9d89b9b` | state format 9 for batch leases (`EligibilityEnvelopeV1::operation_batch`, `CompletionLeaseBookV1::batch_members`), both omitted while empty, so a root without batch leases encodes as before apart from the number (G-125); one semantic hash line for G-122 and G-125 (below); the descriptor gains the ingress `resource_demand_expiry_wake_v1`, the lifecycle's target for it, and the event `canwu.resource.demand_expiry_deferred.v1` in the lifecycle's `emits`; the hot terminal bucket format (2) and the live bucket format (3) are unchanged |
| `canwu-production` plugin | version `0.30.0` (the crate version); `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` 4; `PRODUCTION_SEMANTIC_HASH` `54026053…567f` | version `0.31.0`; `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` 4; `PRODUCTION_SEMANTIC_HASH` `ca46aef37a7f82776123f0f1721b15362799abeb1bd9fa81a035c0b4d512753c` | no format number moves; the hash line names the archive horizon (G-138 step A, below); `ProductionLimitsV1.archive_horizon_min_age`, the archive head's `horizon` and `commit_stamps`, the directory's `horizon`, and `VerifiedProductionArchiveCommitV1.horizon` are new and omitted when unset; the input-leg fix adds nothing to the hash line |
| `canwu-fiscal` plugin | version `0.7.0-experimental`; `FISCAL_RUNTIME_SCHEMA_VERSION` 7; semantic hash `c0ec6a49…1475` | version `0.8.0-experimental`; `FISCAL_RUNTIME_SCHEMA_VERSION` 8; semantic hash `52a26ae351e7334034c49cc9a8ee389e73dcc175b2ecf07c17429adc5bc54bf4` | schema 8 covers the root's new `scope_count`, index pages that are no longer create-only (G-124), and the horizon fields `FiscalRoot.archive_horizon_min_age`, the archive head's `horizon` and `commit_stamps`, the directory's `horizon`, and `VerifiedFiscalArchiveCommitV1.horizon`, all omitted when unset (G-138 step A); one semantic hash line for both packages (below); the `canwu.fiscal:index` schema drops `DomainRecordMutationPolicy::CreateOnly` and the settle system writes it; `FISCAL_CONTENT_SCHEMA_VERSION` (1) and the fiscal archive blob format (1) are unchanged |
| `canwu-military` plugin | version `0.24.0`; payloads at `SCHEMA_VERSION` 3 | version `0.31.0`; payloads at `SCHEMA_VERSION` 4 | the crossing record gains `wave_men` and `intercept_sum_bp`; the rulebook gains `wave_awaits_host`, so every rulebook's `rules_hash` moves, even with the flag off; the plugin version is part of its semantic hash, so the hash changes for every resolver; the plugin keeps one schema version for all its payloads, so no 0.30.0 military record or rulebook loads; commands carry no schema number, and no random stream is added (G-126, G-115) |
| `canwu.ming-fiscal-reference` plugin identity | `2`, semantic hash `e5bde20a…2855` | `2`, semantic hash `e5bde20a…2855` | unchanged |
| `ROUTING_ALGORITHM_VERSION` | `canwu-routing.v2` | `canwu-routing.v2` | unchanged: a bounded plan is byte-identical to the unbounded one, and `canwu-routing` persists nothing (G-123) |

Plugin semantic hashes (BLAKE3, lowercase hex, of one line, with one space
after each comma and colon):

- `canwu-resource`: `b80ec39c…8dee` →
  `d4e29955e8b7dc765986c0fbf8f020d562f2d7a3f1c197f2827a6b1cb9d89b9b`, of
  `canwu-resource plugin semantic hash 0.31.0: a demand expires at its instant
  without an allocation pass, the lifecycle sweeps expired demands before and
  after the operations of each boundary it runs in, chooses and sizes the due
  demands from the live root first and expires those that fit the free room in
  expiry order, passing over the rest, walking past the budget only to find a
  demand it can expire now, copies the root once after every attach, schedules
  no timed retry for want of room, emits a demand expiry deferral event in
  each boundary that leaves demands due, and keeps one wake at the earliest
  expiry instant after the boundary, withdrawing superseded wakes, batch
  completion leases bind several operations of one holder in one single-step
  lease, each member settles under its own key and names exactly its own
  targets against the records as earlier members left them, a batch lease
  reserves at most the terminal records its members and its release write, by
  kind with the closure reservations and intermediate links they declare, up
  to 64, and once a member settles only what its unsettled members and its
  release may still write, the lease's locks follow those records while a
  member waits, a refused member is refused alone, a demand closure or
  transfer link past what its member reserved is refused alone, a release
  frees at once the targets only released members name`. The line names both
  resource packages, G-122 and G-125, and the integration fix X1 (a batch
  lease frees a settled member's room at once). `canwu-economy-reference` takes this constant, so its projection
  hash follows it.
- `canwu-production`: `54026053…567f` →
  `ca46aef37a7f82776123f0f1721b15362799abeb1bd9fa81a035c0b4d512753c`, of
  `canwu-production 0.31.0 semantics: an archive horizon commit moves the
  archive base, archive walks stop at the base, applied archive commits are
  stamped while the horizon limit is set`.
- `canwu-fiscal`: `c0ec6a49…1475` →
  `52a26ae351e7334034c49cc9a8ee389e73dcc175b2ecf07c17429adc5bc54bf4`, of
  `canwu-fiscal plugin semantic hash 0.8.0-experimental: a fiscal scope
  installed in a running campaign, an archive horizon commit moves the archive
  base, archive walks stop at the base, applied archive commits are stamped
  while the horizon limit is set`. The line names both fiscal packages, G-124
  and G-138 step A.

**The decision archive through `canwu-api` (`canwu-api`, `canwu-sim`,
`canwu-decision`: downstream gap G-136).** Additive. No format number and no
semantic hash moves.

- **Three calls on both handles.** `Canwu` and `CompactedCanwu` gain
  `prepare_decision_archive(&[DecisionHistoryKey])`,
  `commit_decision_archive(&PreparedDecisionArchive, &dyn
  DecisionArchiveProvider)`, and `load_decision_history(&DecisionHistoryKey,
  &dyn DecisionArchiveProvider)`. A host on `canwu-api` can archive closed
  tickets, attempts, and traces, and load them back. `Simulation` gains the
  same three and `CompactedSimulation` gains `load_decision_history`. Every
  type in the signatures was already re-exported.
  `Canwu::commit_decision_archive` is the one new `&mut self` method on
  `Canwu`, and it goes through `gated!`.
- **The commit is maintenance ingress.** It is the existing canonical
  maintenance ingress, due now at priority 0. The next boundary applies it or
  records it `RejectedStale`. One archive commit applies per boundary, so a
  backlog over 4,096 keys takes one boundary per batch, and a later batch in
  the same boundary is `RejectedStale`.
- **What makes a commit stale in its boundary.** A decision admitted earlier,
  a seat rebinding that cancels an open ticket, or another archive commit
  applied earlier. A preparation that went stale before the commit call fails
  the call with `InvalidDecision`, and nothing is queued.
- **The "already queued" check matches pending ingress only.** A commit that
  was already decided, applied or `RejectedStale`, no longer blocks a new
  commit with the same token. `Canwu` and a sealed or released run now answer
  alike.
- **A never-held key.** `load_decision_history` returns `None` for a key the
  run never held when the key's bucket is resident, and
  `decision_history_location` answers `Absent` for it. Before, a blob-only
  provider got an error. It also returns hot records, so one call serves
  before and after an archive. A cold bucket still needs a provider that
  serves bucket pages. A bucket is cold after a paged-checkpoint restore, in
  every run that descends from that restore, until the run archives into it
  again.
- **Errors.** The commit calls can return `InvalidDecision`,
  `IdempotencyConflict`, `MixedCommandIngress`, and `PluginNotActive`.

**A crossing's running interception sum and its own wave size
(`canwu-military`: downstream gaps G-126 and G-115).** Military
`SCHEMA_VERSION` 4 and plugin version `0.31.0` (see the table).

- **`InterceptMode::RunningSum`.** A third intercept mode that intercepts with
  no draw. Each crossing record keeps `intercept_sum_bp`, which starts at
  5,000 (`INTERCEPT_SUM_START_BP`). Each judged wave adds its score, clamped
  to 0..=10,000, and the wave is intercepted when the sum passes a multiple of
  10,000. Sixteen waves at 2,020 intercept waves 3, 8, and 13.
  `intercept_running_sum` is the pure rule. `Threshold` and `KeyedDraw` are
  unchanged.
- **Only a judged wave moves the sum.** A wave is judged when an eligible
  interceptor is present and a fight is possible. A zero slot, no interceptor,
  an ineligible interceptor, and an interceptor with no fight possible all
  leave the sum. The sum exists in every mode but moves only under
  `RunningSum`.
- **A wave size per crossing.** `wave_men: Option<u64>` on `OrderCrossingV1`,
  on `CrossingStateV1`, and on `MilitaryCommandV1::ReviseCrossing`. `None`
  means the rulebook's figure. Zero passes the slot, as a closed river does.
  The river band applies after the capacity.
- **A host-set sum.** `ReviseCrossing { intercept_sum_bp }` sets a crossing's
  sum, so a host can carry a sum across a cancel and re-order. The range is
  5,000..=`MAX_INTERCEPT_SUM_BP` (5,000 + 10,000 × `u32::MAX`); a value
  outside it is refused at admission with `ValueOutOfRange`. Only the sum
  modulo 10,000 decides. A stored record may hold up to twice the ceiling,
  because waves judged after a host value keep adding.
- **Only a trusted issuer sets either.** A non-trusted order or revision that
  carries `wave_men` or `intercept_sum_bp` is a recorded `InvalidAuthority`
  rejection, and a host cut stands.
- **`CrossingRulesV1.wave_awaits_host`.** An opt-in rulebook flag, `false` by
  default and when missing from the JSON. With it on, a crossing whose
  `wave_men` is `None` passes its slots like a closed river until the host
  sets it. A trusted `OrderCrossing` that names `wave_men` lands from its
  first slot.
- With `RunningSum` not chosen and `wave_awaits_host` off, a crossing behaves
  as in 0.30.0.

**A fiscal scope installed at runtime (`canwu-fiscal`: downstream gap
G-124).** Fiscal runtime schema 8 and plugin version `0.8.0-experimental` (see
the table).

- **`FiscalAction::InstallScope { binding: FiscalScopeBinding }`** (serde tag
  `install_scope`) installs a scope in a running campaign, under the office of
  `binding.institution`. Its target is
  `FiscalActionTarget::Office(institution)`. The issuer must act under an
  authority binding of that institution, as principal or acting actor; an
  install under a binding of another institution is refused at admission.
- **Settlement does what `FiscalState::add_scope` does on an authored state.**
  It makes an empty ledger at revision 1, ranked in ID order. It makes the
  region's jurisdiction if the region had no scope. It updates the office and
  jurisdiction counts, both scope indexes, the root's new `scope_count`, and
  the rows of every observer of the office.
- **Index pages are no longer create-only.** An install rewrites them from its
  place on, and adds a page when the last is full.
- **An ID is never reused.** An ID already bound, at genesis or by an install,
  is a recorded rejection with `FISCAL_SCOPE_ALREADY_BOUND`. Re-installing a
  genesis ID with the same binding is refused too.
  `FISCAL_SCOPE_BINDINGS_EXHAUSTED` names the scope cap.
- **An action on the new scope waits one boundary.** As a separate command in
  the install's boundary, it alone is refused at admission ("fiscal action
  scope is unavailable"), and the install still settles. In the same batch,
  the whole batch is refused, the install included. The action applies in the
  boundary after, against revision 1.
- **Refusal order.** Stale revision; the ledger-write limit; issuer authority;
  the per-boundary and per-record action limits; already bound; the
  institution re-check; the scope cap; record validity, budgets, and the
  observer row cap. A refused install keeps nothing.
- **Cost.** An install rewrites the office's ledgers that sort after the new
  ID, the affected observers' rows, and the index pages from its place on. An
  ID that sorts last rewrites no other ledger and one index page. Observers of
  the office are owed their reports again; only changed parts publish.

**A resource-root re-attach that costs what changed (`canwu-resource`:
downstream gap G-139).** A host read path. No signature, format number, or
semantic hash changes.

- **An unchanged live root costs nothing.** While the run holds the same live
  root allocation the kept reader read, `ResourceRootReader::reattach` checks
  no bucket, decodes nothing, attaches nothing, and takes the kept state. The
  live root's identity is the run's allocation, not its version; the rustdoc
  of `reattach` and of `CanwuRun::domain_record_shared` states this as a
  contract for anyone who implements `CanwuRun`.
- **A changed live root costs its changed buckets.** When the kept reader read
  the whole root, the re-attach decodes and attaches only the changed buckets,
  and the unchanged buckets' records move with their maps. Unchanged buckets
  are not validated again. Other re-attaches (named records, a view, a failed
  request, changed bucket counts) work as in 0.30.0.
- **One new refusal.** A whole re-attach refuses a new live root whose
  participant grants collide with a hot terminal participant in an unchanged
  bucket, with the error a fresh whole read gives ("resource bucket ledgers
  differ from the stored entries").
- **Diagnostics.** `ResourceRootReader::buckets_checked` and
  `records_attached`, both `#[doc(hidden)]`.

**A bounded route search and a one-to-many reach (`canwu-routing`: downstream
gap G-123).** Two methods on `RoutingIndex`. No new public type, no format
number, no semantic hash; `ROUTING_ALGORITHM_VERSION` stays
`canwu-routing.v2`.

- **`RoutingIndex::plan_route_with_bound(&RoutingRequest, &EdgeConditionSet,
  impl FnMut(&RoutingNodeRef) -> SimDuration)`.** A goal-directed search keyed
  on arrival plus a caller bound. Under a consistent bound it returns exactly
  the plan, digest, and refusal of `plan_route_with_conditions`. It checks the
  bound on every connection it relaxes and falls back to the unbounded search
  on the first violation: the same answer in more time. A bound that is wrong
  only on connections the search never relaxes goes unseen, and the answer may
  then be another valid route or a refusal. The bound is read once per node
  per call; the destination's bound is 0 and a negative bound counts as 0.
  `BoundedLabelCorrectingV1` with a bound is planned unbounded.
- **`RoutingIndex::reach(&RoutingNodeRef, SimTime, SimDuration,
  &RoutingPolicy, &EdgeConditionSet)`.** One search lists every node reached
  within the horizon, with the arrival the per-node plan gives, sorted by node
  ID. It ignores `policy.algorithm`. A negative horizon gives an empty list, a
  horizon that overflows `SimTime` means no limit, and the limit is inclusive.
  It reports the arrival of the label the search keeps; it is not a search of
  every route within the policy's limits.
- **The node budget.** `max_expanded_nodes` counts settled nodes in both new
  searches, where the existing search counts every pop. So a bounded plan may
  answer a request the existing search refuses for its budget, never the
  reverse.
- **Timing.** The acceptance is 10,000 bounded plans at p99 ≤ 0.5 ms in a
  release build, on a network of 4,000 nodes and 20,000 connections with a
  200-entry overlay. The release run measured p50 82 µs and p99 394 µs for
  the bounded search, p50 1,477 µs and p99 3,652 µs for the unbounded search
  on the same requests, and 991 µs for one `reach`. The figures are for that
  network and its bound, not a promise for every network.
- **Memory.** The compiled network keeps search workspaces for bounded plans
  in a pool. Clones of an index and its `reobserve` cuts share one pool. A
  workspace is made on first use and freed with the last clone or cut of the
  index. Between queries one workspace holds about 544 B per node plus
  32 KiB, about 2.2 MB at 4,000 nodes. The pool is capped at
  `available_parallelism()`, or 4 when that is unknown, so it holds about
  35 MB at 16 threads. A running exhaustive search uses at most about 11 MB
  on that network, and its workspace is shrunk back when the search ends.

**The knowledge arrivals read (`canwu-knowledge`, `canwu-sim`, `canwu-api`:
downstream gap G-130).** Additive. No format number and no semantic hash
moves, and the knowledge commitment root is unchanged.

- **`SimulationView::knowledge_arrivals(schemas, learned_after, after,
  limit)`** returns one page of `KnowledgeArrival { holder, record, local,
  schema, learned_at }` for every held entry of the named schemas learned
  strictly after the cut, in holder order and then the holder's page order. It
  never returns a payload. Its pages equal the union of one `FullHistory`
  `knowledge_records` page per holder at the same cut, staged entries of the
  settling boundary included. An empty `schemas` names every schema, and the
  limit is 1 to 1,000.
- **The grant.** The read needs the existing `canwu.core.knowledge` read;
  without it the call is refused with `UndeclaredStateRead`. It is an
  omniscient boundary-system read that lists every holder, not an actor-facing
  API. A cursor is valid within one view, which is one handler call.
- **New types.** `KnowledgeArrival`, `KnowledgeArrivalCursor`, and
  `KnowledgeArrivalPage`, re-exported by `canwu-api`;
  `StagedKnowledgeArrivals` and `HolderLedgers::arrivals` in
  `canwu-knowledge`.
- **A derived index, not saved.** A run made fresh maintains the index on
  every change. A loaded run builds it once, on its first arrivals read after
  the load, from held entries only. It tracks held entries: retiring an entry
  removes its index entry.
- **Memory**, from the types (64-bit, `imbl` 7.0.2), not from a heap profile:
  47 to 94 bytes per held entry (near 90 for append-ordered writes), 0 per
  (schema, instant) group, about 150 to 250 per schema ever seen, and per
  holder an 8-byte pointer plus one shared `Arc`.
- **Cost of a read.** One seek per named schema and instant after the cut that
  has an entry, per page, plus one seek to the window, plus the entries in the
  window. A schema with no arrival after the cut costs one seek and opens no
  holder ledger. A cut far in the past is not cheap.
- **The cut rule**, word for word from the rustdoc: "A reader whose last read
  was at a boundary of time `T` reads next with `learned_after` one minute
  before `T` (`SimTime::from_minutes(T.as_minutes() - 1)`), so the read
  returns every arrival learned at `T` or later. It must remember every
  (holder, record) pair it has seen with a learned time of `T`, seen at any of
  its reads at any boundary at `T`, not only the last one, and drop those
  pairs from what the read returns. Pairs learned before `T` may be forgotten.
  A first read uses `SimTime::from_minutes(i64::MIN)` and remembers nothing.
  Read so, every entry held at a read is reported once, at the first read that
  sees it, whatever the boundary instants. An entry that leaves its holder
  (retired or removed) before any read sees it is never reported."

**The record change index (`canwu-sim`, `canwu-api`: downstream gap G-129).**
Continuation checkpoint format 5 (see the table). No other format number and
no semantic hash moves.

- **Opt in per run.** `RunConfiguration::record_change_window` is a count of
  boundaries: 0, the default, is off, and the maximum is
  `MAX_RECORD_CHANGE_WINDOW` (4,096). Set it with `with_record_change_window`;
  `RunConfigurationSnapshot::record_change_window()` reads it. The run then
  keeps the domain-record changes of its last N settled boundaries.
- **Opt in per kind.** A boundary system lists the kinds it wants in
  `BoundarySystemContract::record_change_reads`. Only kinds some registered
  boundary system lists are indexed. A change read without the kind's
  state-key read, or a list that is not sorted and deduplicated, fails
  registration with `InvalidPluginRegistration`.
- **Two reads.** `SimulationView::domain_record_changes_of_kind(kind, since,
  after, limit)` returns a `DomainRecordChangePage { kind, since, through,
  changes, next }` of every change in boundary and position order.
  `SimulationView::domain_record_kinds_changed(since)` returns
  `DomainRecordKindsChanged { since, through, kinds }`. New types:
  `DomainRecordChangeKind { Created, Updated, Retired }`,
  `DomainRecordChangeCursor`, and `DomainRecordChangeEntry`.
- **`since`.** It means changes of boundaries with ID greater than `since`,
  and it is answerable while `since >= latest − window`. An older `since`
  fails closed with the new `ErrorCode::RecordChangeWindowExceeded`
  (`record_change_window_exceeded`); a `since` past the latest is
  `ValueOutOfRange`. A boundary system's latest is the boundary before its
  own.
- **A boundary system reads the changes only of the kinds it lists itself.**
  The page read refuses another kind with `UndeclaredStateRead`, and the kinds
  read leaves it out. Plugin commands and event systems may read any kind some
  boundary system lists.
- **Deletions.** A deletion reads `Retired`, so a record retired and then
  deleted reads `Retired` twice at consecutive versions. A marker that a
  watermarked kind drops (G-137) reads nothing.
- **Derived, like the settled-boundary ledger.** The index is kept across a
  seal and a release, shared by a fork, rebuilt on snapshot restore, and
  carried and checked by the continuation checkpoint.
- **Byte cost.** A run that sets the window to N keeps the changes of its last
  N settled boundaries for every listed kind. Memory and
  continuation-checkpoint size grow with N times the indexed changes per
  boundary: about 280 bytes of memory and 164 bytes of checkpoint JSON per
  change, or about 14 MB and 8.4 MB at N = 1,024 with 50 indexed changes a
  boundary. Kinds no system lists, and a window of 0, cost nothing.
- **For plugin authors.** `record_change_reads` is part of the plugin
  descriptor. A plugin build that adds or removes a change read no longer
  loads saves written by the previous build (`PluginManifestMismatch`), as
  with any contract change.

**The production input-leg archive fallback (`canwu-production`: an engine
fix).** No format number and no semantic hash moves, and nothing is added to
the production hash line. Only a private function body changed.

- **The fix.** A held input's consumed allocation leg is read from the
  resource archive once an archive commit takes it, with the same version and
  `Consumed` check as before. The consumption and the outcome beside the leg
  already had this fallback.
- **The load failure on 0.30.0.** Once an ordinary archive commit took a held
  input's consumed allocation leg, every production restore of that root
  failed with "production input allocation leg is unavailable at restore":
  `from_production_snapshot_json`, `from_production_checkpoint_journal`, and
  `replay_production_from_journal`, with and without `_with_archives`, and the
  host-side `validate_production_resource_continuation`.
- **The live-run stall on 0.30.0.** Once an archive commit took a facility
  project's input consumption and leg,
  `enqueue_production_resource_continuation` and its `_in_scope` form refused.
  The project had no continuation witness, so every `AdvanceFacilityProject`
  was a recorded rejection and the project never advanced.
- Both effects are in host-called APIs only. With no resource archive provider
  and a missing leg, the error text is now the shared "production continuation
  requires the resource archive provider after evidence compaction".

**Decisions of several issuers admitted in one boundary (`canwu-sim`,
`canwu-api`: downstream gap G-121).** No signature, format number, or semantic
hash changes. The behaviour changes below apply to every host.

- **An ahead revision, when due now.** `enqueue_decision` accepts an
  `expected_revision` ahead of the current revision, but only for a decision
  due at the current instant. A host can queue N issuers' decisions with
  nested commands for one instant, the k-th naming revision `R + k − 1`. One
  boundary admits all N and the next settles every fiscal batch: two
  boundaries per instant whatever N is, instead of N + 1. A revision behind
  the current one, or ahead for a later instant, is refused at enqueue with
  `SimulationRevisionConflict`, and nothing is queued. 0.30.0 refused every
  revision other than the current one, so this is only a widening. Admission
  still requires the exact revision.
- **The counting rule.** The boundary at the current instant starts at
  revision `R`. Before the k-th decision due at that instant come every
  tracked command due at that instant, whenever it was queued, and every
  decision ahead of it in priority and queue order that carries a nested
  command, whether the host queued it or a boundary generated it. A chain with
  an uncounted step fails closed: each decision is rejected with
  `SimulationRevisionConflict`, and no command runs.
- **A refused decision's command takes a revision.** When a decision that
  carries a nested command is refused, the boundary gains one rejected
  `CommandAttemptRecord`, listed in `boundary.admitted_attempts`. Its code is
  mapped from the decision's refusal, or is the command's own ingress error
  first. Its message is `decision request <id> was refused before its command:
  …`. The revision after the boundary is one higher. So the command journal
  root, the checkpoint hash, and the authoritative state hash differ from
  0.30.0 for the same inputs, and any cross-version golden digest moves. This
  holds also for a host that queues one decision per boundary.
- **Request semantics.** The nested command request ID now has an outcome:
  `command_outcome` returns the rejection. After the retention period it
  retires, so a later request with that ID gets `RequestOutcomeRetired`.
  Before, it stayed in use and got `IdempotencyConflict`.
- **Messages.** Every revision conflict that arises inside the admitting
  boundary carries the suffix `; misaligned in this boundary: …`, which names
  the cause. That includes a lone decision beaten by a same-instant tracked
  command, and a boundary-generated random decision. The new constant
  `DECISION_REVISION_MISALIGNED`, re-exported from `canwu-sim` and
  `canwu-api`, marks it. The code is unchanged.
- **Fiscal limits.** The fiscal per-boundary limits (65,536 actions, 64 per
  record, 65,536 ledger writes) now cover all N issuers together. Two issuers
  that touch one target at one instant: in one round the later overwrite is
  stale.
- **A snapshot fix.** Snapshot validation left a refused decision with a
  nested command in its rebuilt queue, so a later boundary failed validation.
  Validation now takes a decision's nested-command expectation from the
  command journal, so a restore after a decision attempt is archived succeeds.

**One completion lease for several operations (`canwu-resource`: downstream
gap G-125).** Resource state format 9 (see the table). The semantic hash line
is the combined one above.

- **A batch lease.** A completion lease can bind a batch of up to 6 operations
  of one holder (`MAX_COMPLETION_BATCH_MEMBERS`):
  `EligibilityEnvelopeV1::operation_batch`, built with `bound_to_batch`. It is
  taken in a single step, and the resource plugin is its only participant. The
  four-step `Acquire` path refuses a batch. One lease a minute per holder
  stays the rule.
- **Members settle alone.** Each member settles once, at the lease's instant,
  under its own key, with its own outcome and receipt. A failing member is a
  recorded rejection on its own, and the rest settle. Members settle in
  canonical ingress order, not key order.
- **Member kinds.** `Credit`, `ExternalOutflow`, `Loss`, `BeginTransfer`, and
  `CompleteTransfer`. `Consume`, `ConsumeBatch`, and `BeginExchange` are not
  batch members. A tracked command, an external-inflow `Credit` included, may
  redeem a batch lease under a member's key.
- **Targets.** The activation refuses a batch whose grant does not lock
  exactly the union of its members' targets. At redemption an operation's
  targets must equal its member's targets exactly; a mismatch is refused at
  settlement as `invalid_authority`, and the key is spent. A member names an
  account or transfer revision as the lease found it, and the engine rebases
  it onto the record as earlier members left it. Only account and transfer
  revisions are followed.
- **What a batch lease reserves.** 2 records for its closing `Release`
  (`COMPLETION_BATCH_LEASE_RECORDS`), plus each member's: `Credit` or
  `ExternalOutflow` 2; `Loss` 3; `BeginTransfer` 5 + L, where L is the
  intermediate links the host declares (at most 13,
  `MAX_BATCH_MEMBER_INTERMEDIATE_LINKS`); `CompleteTransfer` 5 + 2k, where k
  is the demand's reservations the host declares. The total is capped at 64
  (`MAX_BATCH_COMPLETION_RECEIPTS`). The lease's `recipe.receipts` must equal
  that sum exactly, or the lease is refused as `limit_exceeded`. A lease of
  one operation still reserves 16.
- **Past what a member declared.** An intermediate advance past a cart's
  declared L is refused as `limit_exceeded`. An acceptance whose demand closes
  with more reservations than the declared k is refused alone as
  `limit_exceeded`, before anything is written, and the key is spent.
- **Release.** A `Release` ends the members left. It gives up at once the
  targets that only released members name. The lease ends when its last
  started transfer ends. An activated lease never expires, as in 0.30.0.
- **New API.** `CompletionBatchMemberV1` (with `targets`,
  `closure_reservations`, `intermediate_links`, the builders
  `with_closure_reservations` and `with_intermediate_links`, and
  `terminal_records()`), `CompletionBatchMemberStateV1`,
  `CompletionBatchBudgetReasonV1`, `completion_batch_member_records`,
  `batch_lease_can_fit(&[CompletionBatchMemberV1]) -> Result<u16,
  CompletionBatchBudgetReasonV1>`,
  `CompletionCapacityRecipeV1::batch_lease_units()`,
  `EligibilityEnvelopeV1::batch_member`, `CompletionLeaseBookV1::is_batch` and
  `batch_member_state`, and
  `ResourceState::demand_closure_reservations(&ResourceTransferId)`.
- Leases without a batch behave, encode, and digest as in 0.30.0.

**A demand that expires at its instant without an allocation pass
(`canwu-resource`: downstream gap G-122).** No format number moves and no
persisted field is added. The semantic hash line is the combined one above. No
public signature changed.

- **The sweep.** The resource lifecycle expires every demand whose
  `expires_at` is at or before the boundary's time, in every boundary it runs
  in. It sweeps before the boundary's other resource packets and once more
  after them. An expired demand reads `Expired`; its `fulfilled` quantity is
  kept and its reservations are released. The records are the ones an
  allocation-pass expiry writes. A sweep expiry writes no outcome record,
  because it has no operation key.
- **Choose first, then expire.** The sweep sizes each due demand's closure
  from the live root: 1 + 2 × reservations, less records already hot, and 0
  when an open transfer or a reserved leg holds the closure. In expiry order
  it takes the demands that fit the free archive room and those whose closure
  adds no record, and passes over the rest, so a large closure never holds
  back a smaller one. It then attaches only the chosen closures, copies the
  root once, and expires them.
- **The budget.** A sweep chooses at most `limits.max_allocation_candidates`
  demands, or passes over as many misfits. When the budget runs out, the walk
  goes on only to find a demand it could expire now; if there is one, the
  plugin queues one zero-delay wake at the same instant. Demands that can
  never fit count against neither cap.
- **The wake ingress.** `RESOURCE_DEMAND_EXPIRY_WAKE_INGRESS`
  (`resource_demand_expiry_wake_v1`, class `ScheduledSystem`, payload
  `{"format_version":1}`) is public, and a host may queue it. The plugin keeps
  one wake pending at the earliest expiry instant after each boundary and
  withdraws the ones a settlement superseded. The expiry index holds no empty
  key.
- **The helper and its load rule.** `enqueue_resource_demand_expiry_wake(run)
  -> Result<Option<IngressReceipt>, CanwuError>` queues the first wake for the
  demands of the opening scenario. It leaves a loaded run unchanged. With the
  head after now, it queues at the head unless a wake is pending there. With
  the head at or before now, it queues at now only when no expiry wake is
  pending and the run has settled no boundary. Otherwise it returns `None`.
- **No timed retry.** A demand left due for want of room (an archive backlog,
  lease reservations, or root bytes) reads `Open` past its instant. The
  boundary of the resource write that frees room sweeps it: an archive commit,
  a lease completion or release, or a settlement. A demand whose closure an
  open transfer holds expires at its instant even when the room is full. A
  closure that can never fit (more than 127 reservations at the canonical
  room) never expires, as in 0.30.0.
- **The deferral event.** A boundary whose sweep leaves demands due for want
  of room emits one `canwu.resource.demand_expiry_deferred.v1` event
  (`RESOURCE_DEMAND_EXPIRY_DEFERRED_EVENT`, read back with
  `ResourceDemandExpiryDeferredV1::from_event`). Its fields are `at`, `due`,
  `reason` (`archive_backlog`, `reserved_capacity`, or `root_limit`), and
  `budget`. It names no packet and no entity. Sweep traces are not
  `canwu.resource.ingress_skipped.v1` events; that event stays one per
  admitted packet that settled nothing.
- **Operations at or after the instant.** An amendment, cancellation,
  consumption, transfer start, or batch item on an expired demand or its legs
  finds it `Expired` and is refused. In 0.30.0 it found the demand open unless
  a pass ran first. Expiry is at `expires_at <= now`, the instant itself. A
  completion lease certified on such a leg keeps its reserved slots until the
  host releases it.
- **The visit obligation.** A host that steps with raw `settle_boundary` must
  settle a boundary at each pending wake instant. Settling past one is refused
  with `InvalidBoundary`. `advance_canonical` and `step_canonical` already
  settle at each wake, so a host that advances time is not affected.
- **Refusals that read differently.** A debit certified inside a grant window
  but settled after the demand ended is refused as `version_conflict`. In
  0.30.0 it was `invalid_authority`, "not current at the debit time", which
  can no longer happen, because every granted demand ends inside its grant
  window. A demand submitted after its own expiry instant reads `Expired` with
  nothing fulfilled, because it expires in the boundary that settles it; in
  0.30.0 such a granted demand read `RejectedMinimum` with
  `access_grant_unavailable`. A lease cannot lock a demand at its own expiry
  instant, because the sweep runs before any lease packet.
- **Other effects.** An expiry moves the root revision, so an `Allocate`
  queued earlier for a later instant is then refused as stale. A boundary with
  nothing for the resource plugin now reads the expiry index of the live
  root's encoded value (one key per distinct expiry instant); before, it read
  nothing of the root. An allocation pass still expires the demands it finds
  past their instant, under its 0.30.0 room rule.

**Watermarked record identities (`canwu-sim`, `canwu-api`: downstream gap
G-137).** No format number moves and no persisted struct changes shape. No
Canwu semantic hash moves, because no Canwu plugin opts in.

- **Opt in per kind.** A record schema can declare `identity_reuse:
  DomainRecordIdentityReuse::Watermarked`. The default, `Refused`, behaves
  exactly as before. Only `DomainRecordClass::Record` kinds can opt in.
- **The watermark** of a watermarked kind is its greatest ID in the store,
  live or marked, in the store's canonical byte order. Nothing new is
  persisted. `SimulationView::domain_record_watermark(&DomainRecordKind)`
  reads it and needs a read grant on the kind.
- **A create at or below the watermark** is refused with the new
  `ErrorCode::DomainRecordIdentityBelowWatermark`
  (`domain_record_identity_below_watermark`). It fails the boundary, as a
  duplicate create does. The expected refusal is the plugin's own pre-check
  through `domain_record_watermark`.
- **Markers leave in the commit.** After each validated mutation bundle (a
  boundary or owner-authorized maintenance), the kernel removes every deleted
  record of a watermarked kind except the kind's greatest ID. So a watermarked
  kind keeps at most one marker. A release does not change state: fork, seal,
  release, restore, and replay all see the same store.
- **Creates stay in one write stage.** `BoundarySystemContract::creates:
  Vec<StateKey>` declares which kinds a boundary system creates, and accepts
  only entries that are also in `writes`. Registration refuses a watermarked
  kind whose creating systems sit in two write stages, with
  `InvalidPluginRegistration`. A create of a watermarked kind from a system
  that does not list it fails the boundary with `UndeclaredStateWrite`.
  Updates, retirements, and deletes may come from any stage. Owner-authorized
  maintenance may create without a declaration.
- **The snapshot audit checks `creates` too.** A full-snapshot restore refuses
  a history in which a system created a watermarked kind it does not list in
  `creates`, with `InvalidSnapshot`, as live settlement refuses it.
- A downstream plugin that opts in changes its schema's encoding and should
  move its own semantic hash.

**Production and fiscal archive horizons (`canwu-api`, `canwu-production`,
`canwu-fiscal`, `canwu-sim`, `canwu-decision`: downstream gap G-138, step
A).** Kernel formats are unchanged. The production and fiscal semantic hashes
move (see the table).

- **Opt in.** `archive_horizon_min_age` on `ProductionLimitsV1` and on
  `FiscalRoot`. Without it no key is added to any encoding. Only campaigns
  activated with the limit get a horizon.
- **Stamps and the base.** Applied archive commits are stamped from boundary
  time, at most 64 stamps per minimum age (`ARCHIVE_HORIZON_STAMPS_PER_AGE`).
  A horizon commit moves the archive's base to the newest commit stamped
  before `now − min_age`. Its lookup index covers the base onward, and walks
  and audits stop at the base. The base is never the horizon commit itself.
  `prepare_production_archive_horizon` and `prepare_fiscal_archive_horizon`
  prepare it; the fiscal horizon can be receipt-only (book limit 0).
- **Plugin formats.** `ProductionLimitsV1.archive_horizon_min_age` and
  `FiscalRoot.archive_horizon_min_age`; the archive heads' `horizon` and
  `commit_stamps`; the directories' `horizon`;
  `VerifiedProductionArchiveCommitV1.horizon` and
  `VerifiedFiscalArchiveCommitV1.horizon`. All are omitted when unset.
  `FISCAL_RUNTIME_SCHEMA_VERSION` stays at 8.
- **The lookup answer.** `archived_production_terminal_record` and
  `archived_fiscal_record` return `canwu_api::ArchivedRecordV1<T>`:
  `Found(T)`, `BehindHorizon(B)`, or `Absent`, with `found()` and
  `as_found()`. Once a horizon has applied, every miss is `BehindHorizon`, a
  key never archived included. `Absent` is exact only before any horizon.
- **The host's sweep.** `archive_sweep_keep_set` over `ArchiveSweepHandle`s
  says what a store sweep must keep. A sweep deletes only in the namespaces of
  the registered archive plugins: the keep set names plugin archive objects
  only, and decision blobs, decision bucket pages, state pages, and evidence
  segments are outside it, even in the same store. Once the run has archived
  decisions, the manifest needs a decision provider that serves
  `load_decision_archive_bucket_page`; with `&()` it fails closed.
  `ArchiveSweepFloorV1` (`base`, `raise`, `merge`, `lowest`) is the host-kept
  sweep floor, and `production_archive_sweep_floor` and
  `fiscal_archive_sweep_floor` give each plugin's floor. The host takes the
  lowest of the durable save's and the live run's floors, merges it into the
  kept store floor, which only rises, and writes it durably before it deletes
  anything.
- **Restore checks.** `check_production_archive_restore` and
  `check_fiscal_archive_restore` load at most three objects per root plus one
  per pending handle. After a sweep only the latest save lineage restores. The
  checks refuse a save outside it whose base, head, head index, or pending
  handle directory left, with the new `ErrorCode::ArchiveBehindHorizon`
  (`archive_behind_horizon`).
- **Refusals of a horizon prepare.** Message prefixes `archive_horizon_unset`,
  `archive_horizon_blocked`, `archive_horizon_empty`, and
  `archive_horizon_unmoved` (production `ValueOutOfRange`, fiscal
  `FiscalArchiveError::Mismatch`). A prepare is refused while a handle is
  open.
- **One change without the opt-in.** Production `store_and_verify` writes
  lookup pages in chunks of at most 8,192 objects or 64 MiB, and no longer
  refuses a batch whose lookup pages alone exceed the object budget. Ordinary
  commits never reach that size.
- **New API, `canwu-api`.** `ArchivedRecordV1`, `ArchiveBehindHorizonV1`,
  `ArchiveSweepFloorV1`, `ArchiveSweepHandlePhase`, `ArchiveSweepHandle`,
  `archive_sweep_keep_set`, and
  `CompactedCanwu::archive_reachability_manifest`.
- **New API, production.**
  `ProductionState::prepare_production_archive_horizon`,
  `production_archive_floor_key`, `production_archive_sweep_floor`,
  `check_production_archive_restore`,
  `ProductionArchiveRetentionHandleV1::sweep_handle`,
  `ARCHIVE_HORIZON_STAMPS_PER_AGE`, `ProductionArchiveHorizonV1`, and
  `ProductionArchiveCommitStampV1`.
- **New API, fiscal.** `prepare_fiscal_archive_horizon`,
  `fiscal_archive_floor_key`, `fiscal_archive_sweep_floor`,
  `check_fiscal_archive_restore`,
  `FiscalArchiveRetentionHandleV1::sweep_handle`,
  `ARCHIVE_HORIZON_STAMPS_PER_AGE`, `FiscalArchiveHorizonV1`, and
  `FiscalArchiveCommitStampV1`.
- **New API, elsewhere.** `canwu-decision`: `impl DecisionArchiveProvider for
  ()`.
- The resource archive has no horizon in 0.31.0. Step B (G-140) follows in a
  later release.

**A fix to the maintenance terminal root after a seal, a release, or a
continuation restore (`canwu-sim`).** The fault was present in 0.30.0, and the
continuation gate found it.

- **The fault.** Each boundary's maintenance terminal root chains from the
  root of the boundary before it. After a seal, a release, or a restore from a
  continuation checkpoint, the next boundary that settled maintenance chained
  its root from genesis instead.
- **The fix.** The run keeps the last root across a seal and a release, and
  the continuation checkpoint carries it as
  `ContinuationCheckpoint::maintenance_root`, in the continuation hash
  material. The field is omitted while the run has settled no maintenance, and
  a restore refuses a value that is not a canonical hash or that comes without
  a boundary head. It ships in continuation checkpoint format 5.
- **What changes.** Boundary hashes differ from 0.30.0 for a run that seals,
  releases, or restores from a continuation and then settles maintenance.
  Those hashes were wrong before: they differed from an unsealed run of the
  same inputs. No snapshot format, commitment format, or semantic hash moves.

The source-incompatible changes are these. New public fields break a struct
literal outside the workspace: `RunConfiguration::record_change_window`,
`ContinuationCheckpoint::record_changes` and `maintenance_root`,
`BoundarySystemContract::record_change_reads` and `creates`,
`DomainRecordSchema::identity_reuse`, `FiscalRoot::scope_count` and
`archive_horizon_min_age`, `ProductionLimitsV1::archive_horizon_min_age`, the
`horizon` and `commit_stamps` fields of both archive heads, the `horizon`
field of both archive directories and of `VerifiedProductionArchiveCommitV1`
and `VerifiedFiscalArchiveCommitV1`, `EligibilityEnvelopeV1::operation_batch`,
`CompletionLeaseBookV1::batch_members`, `CrossingStateV1::wave_men` and
`intercept_sum_bp`, `OrderCrossingV1::wave_men`,
`MilitaryCommandV1::ReviseCrossing`'s `wave_men` and `intercept_sum_bp`, and
`CrossingRulesV1::wave_awaits_host`. The `new` constructors fill each new
field, and the workspace builds every one of these types through them. The new
variants `InterceptMode::RunningSum` and `FiscalAction::InstallScope` break an
exhaustive match. `archived_production_terminal_record` and
`archived_fiscal_record` return `ArchivedRecordV1<T>` instead of `Option<T>`.
`ErrorCode` is `#[non_exhaustive]`, so its three new codes
(`RecordChangeWindowExceeded`, `DomainRecordIdentityBelowWatermark`, and
`ArchiveBehindHorizon`) break no match. One `&mut self` method is added to
`Canwu`, `commit_decision_archive`, and it goes through `gated!`. The release
is therefore a minor version.

Upgrade notes:

- **Pin `=0.31.0`** for `canwu-api` and every extension, and write fresh saves
  with 0.31.0. There is no migration: nothing from 0.30.0 loads. The exact
  engine-version check refuses every 0.30.0 save, a 0.30.0 continuation
  checkpoint is refused by its format as well, and a run that registers the
  resource, production, fiscal, or military plugin would also be refused by
  that plugin's identity. Keep the 0.30.0 engine to read 0.30.0 data.
- Add the new fields to struct literals of the types listed above, or build
  them through their `new` constructors.
- Add arms to exhaustive matches on `InterceptMode` and `FiscalAction`.
- Read `archived_production_terminal_record` and `archived_fiscal_record` as
  `ArchivedRecordV1`, and treat `BehindHorizon` as "not available".
- Rebuild military rulebooks with `wave_awaits_host`; every `rules_hash`
  moves. Only the host sets `wave_men` and `intercept_sum_bp`. For every new
  crossing at a ferry where a cut or a running sum stands, revise it before
  its first wave, or order it yourself, or turn `wave_awaits_host` on: the
  engine keeps no memory per ferry.
- A host that uses resource demands calls
  `enqueue_resource_demand_expiry_wake(run)` once after creating the run and
  after every load, settles a boundary at each pending wake instant if it
  steps with raw `settle_boundary`, and commits archive maintenance early
  enough for the sweep to have room. It sends nothing again after a
  `demand_expiry_deferred` event.
- A host that takes a batch lease plans it with `batch_lease_can_fit`, sets
  `recipe.receipts` to the answer, checks the units with `batch_lease_units`,
  and releases a batch that has refused or unsent members.
- A host that queues a decision chain counts revisions by the counting rule,
  with one priority for the whole chain, and resends a failed chain with a new
  decision request ID and a new nested command request ID. A host that keeps a
  golden digest of a run with a refused decision that carries a nested command
  records it again.
- A host that installs a fiscal scope sends an action on the new scope in the
  boundary after the install, never in the same batch, and gives the scope an
  ID that sorts after the office's existing scopes to keep the install cheap.
- A host that drives a re-read from `knowledge_arrivals` follows the cut rule
  exactly and keeps `T` and the pairs seen at `T` as saved state.
- A host that sets a record change window re-reads the kind in full on
  `RecordChangeWindowExceeded`; a boundary system must not propagate the
  error, which would fail its boundary.
- A plugin that opts a kind in to `Watermarked` mints fixed-width, increasing
  IDs, sets `contract.creates` on the one system that creates the kind,
  pre-checks a create against `domain_record_watermark`, and moves its own
  semantic hash.
- A host that sets an archive horizon sets `archive_horizon_min_age` at
  activation, builds the reachability manifest and each plugin's floor when a
  durable save is written, writes `ArchiveSweepFloorV1` durably before a sweep
  deletes anything, and runs both restore checks on every load.
- A host that kept its own same-root shortcut around
  `ResourceRootReader::reattach` can drop it.
- A host that calls `plan_route_with_bound` passes a consistent bound, not
  only an admissible one.

Known limits:

- **Decision archive.** The run keeps no list of closed tickets, attempts, or
  traces, so the host tracks the IDs it may archive. An archived ticket can no
  longer be named as `parent_ticket`. Unavailable archive history has no error
  code of its own (`InvalidDecision`).
- **Crossings.** The engine keeps no memory per ferry. `CrossingReportV1` does
  not show the sum or the capacity, and the plugin derives no capacity from
  hulls. Under `wave_awaits_host`, a crossing the host never prices stays
  `Open` and never expires.
- **Fiscal scopes.** There is no runtime removal or transfer of a scope. Many
  observers of the office mean a report burst in the install's boundary,
  within the usual publication limits.
- **Re-attach.** Finding the changed buckets is one pass of address
  comparisons over all stored buckets, so it is O(n) in buckets, not O(k) in
  changes. A kept root from a loaded reader decodes both live roots on its
  first changed re-attach.
- **Routing.** `reach` does not take a mid-connection start; the host plans
  the first leg itself and reaches from its `to` node. A plan with a smaller
  node budget can refuse a node `reach` lists.
- **Record change index.** `Canwu` and `CompactedCanwu` have no host-handle
  read of it. The continuation restore cannot detect a wrong kind on a
  non-latest change, other than the retirement before a deletion. At the 4,096
  maximum with 50 indexed changes a boundary, the index takes about 57 MB of
  memory and 34 MB of continuation JSON.
- **Batch leases.** A batch is local to the resource plugin: a
  provider-adapter `Accept`, or an `ExternalOutflow` under an external
  participant's grant, cannot be batched. A refused or unsent member can no
  longer settle, and the lease keeps its locks until the host releases it. A
  corrected operation needs a new lease and a new operation key.
- **Demand expiry.** While room is short a demand reads `Open` past its
  instant, so a reader keeps its own `expires_at <= now` check. A demand that
  can never fit stays due until cancelled: every event-bearing boundary
  decodes the live root, sizes it in both sweeps, and emits one deferral
  event. Demands behind as many misfits as the budget are not examined in that
  sweep. A wake the host queued cannot be withdrawn by the plugin.
- **Watermarked kinds.** An initial-scenario marker that is not the greatest
  ID stays until a bundle deletes or passes it. A skipped ID is refused once a
  greater one exists. `Canwu` and `CompactedCanwu` have no watermark getter;
  the last item of `domain_records_of_kind` is the watermark. A `creates`
  entry that is not a watermarked record kind is ignored but still encoded.
- **Archive horizons.** `BehindHorizon` cannot tell "archived before the base"
  from "never archived". Under the opt-in, walkers other than the restore
  checks report any missing chain directory as `ArchiveBehindHorizon`, store
  damage included. A horizon commit costs memory and time linear in its window
  (about 20 MB at 40,000 production records), twice, and between it and the
  next sweep the store holds two window indexes. A forged but consistent
  initial root can date its pre-activation chain as old on its first day. The
  resource archive keeps its growth until step B.

Version 0.30.0 is a pre-1.0 minor release with one package: `imbl` in place
of `im` as the engine's persistent collections, behind a private seam
(`canwu-core`, `canwu-decision`, `canwu-knowledge`, `canwu-sim`: the owner's
ruling to replace `im`). It changes how the engine keeps its state in memory,
not what it saves or hashes: no snapshot, checkpoint, journal, or commitment
byte changes, no persisted format number moves, no plugin semantic hash
moves, and replay is unchanged. As with any version change, the engine
version in every checkpoint hash changes, first-party plugins that take their
plugin version from the crate version report a new one, and the exact
engine-version check rejects 0.29.0 saves. The release is
source-incompatible: `DecisionState::controllers` and `DecisionState::tickets`
are now methods, not public fields, and five other `canwu-decision` items
trade their `im` types for std collections or iterators. So pin `=0.30.0`
and write fresh saves; nothing written by 0.29.0 loads.

**`imbl` replaces `im` as the engine's persistent collections, behind a
private seam (`canwu-core`, `canwu-decision`, `canwu-knowledge`, `canwu-sim`:
the owner's ruling to replace `im`).** The project owner ruled that `im` be
replaced, because it is no longer maintained. The package has no proposal
under `docs/proposals`: this entry, the module documentation of
`canwu_core::collections`, the comment on `PersistentList::retain` in
`crates/foundation/canwu-core/src/collections.rs`, and the rustdoc of the
`DecisionState` items below are the contract.

What changed:

- **One private seam.** The engine keeps its shared runtime state in
  persistent collections: a clone is O(1) and shares every entry with the
  original. Every first-party crate now reaches them through
  `canwu_core::collections` (`PersistentOrdMap`, `PersistentOrdSet`,
  `PersistentList`, `PersistentHashMap`, `PersistentHashSet`), the only module
  that names the backend. The module is public so that Canwu's own crates can
  use it, but it is `#[doc(hidden)]`, `canwu-api` does not re-export it, and
  it carries no stability promise: its items can change or vanish in any
  release. No supported public signature names its types.
- **Forward only.** No iterator of the seam is double-ended and no map or set
  offers a predecessor lookup, so the types now enforce what was a coding
  rule. The rule came from `im` 15.1, which dropped elements when an ordered
  collection was walked in reverse past three tree levels. A reverse walk may
  be added to the seam only once the backend has passed a test of it.
- **The backend is `imbl` 7.0.2, with its `serde` feature off.** The
  requirement is a caret one (`imbl = "7.0.2"`), like Canwu's other
  third-party dependencies, so a host's lockfile can take a later 7.x patch;
  Canwu's own lockfiles hold 7.0.2. No backend serde code is compiled, so
  nothing on the wire depends on `imbl`'s encoding. `PersistentList` has the
  seam's own serde form, a plain sequence in index order with the bytes of a
  `Vec`. Every other persisted or hashed form walks a collection forward into
  a std collection or one of Canwu's own adapters, the controllers map of the
  decision commitment (`canwu.commitment.decisions.v5`) included.
- **The seam's `retain` does not call `imbl`'s.** `PersistentList::retain`
  calls the predicate once for each element, front to back. When it keeps every element it leaves the list untouched, still
  sharing its root with any clone; otherwise it clones the kept elements into
  a new list. The cause: `imbl` 7.0.2's `Vector::retain` moves elements with
  `FocusMut::swap`, which reaches `Chunk::as_mut_slice_ptr` of
  `imbl-sized-chunks` 0.2.0, and that slice starts at a chunk's first slot,
  ignoring the chunk's front offset. So on a vector in tree form with a chunk
  whose front was popped (by `pop_front` or `push_front`), `imbl`'s `retain`
  keeps the right number of elements but the wrong ones, and for an element
  type that is not `Copy` it reads moved-out slots. `im` 15.1.0 was right on
  the same operations. The comment on `retain` in
  `crates/foundation/canwu-core/src/collections.rs` gives the full
  explanation. The engine's one `retain` call, on the tickets opened in the
  current admission batch when a decision archive commits, is on a list that
  is only pushed and cleared, a shape `imbl`'s own `retain` also handled; the
  seam's own `retain` keeps any later caller on a popped list correct.
- **`sort`, `sort_by`, and `focus_mut` are never forwarded.** `imbl`'s
  `Vector::sort`, `sort_by`, and `focus_mut` take the same `FocusMut` path,
  so the seam offers none of them, and the comment on `retain` says never to
  add them.
- **Differential tests.**
  `crates/foundation/canwu-core/tests/persistent_collections.rs` (it needs
  `canwu-core`'s `collections` feature) checks each seam
  collection against the std collection of the same content: the ordered
  map, set, and list through random edits at 5,000 entries and more, past the
  size where `im` 15.1's reverse walks dropped elements and about four levels
  deep in `imbl`'s ordered trees; `retain` with eight keep patterns on lists
  shaped as sliding windows (pushed at the back and popped at the front, as
  the engine's settled-boundary window is) of 0 to 5,000 elements, with and
  without a live clone; every list method on such a popped list with clones
  alive; equality, ordering, and hashing after single edits; the hash map and
  set by key; and the list's wire form, the bytes of a `Vec`. With `imbl`'s
  own `retain` put back, three of its ten tests fail.
- **Every byte stays.** No snapshot, checkpoint, journal, or commitment byte
  changes, no format number moves, no plugin semantic hash moves, and replay
  is unchanged. The swap changes how state is stored in memory, not what is
  saved or hashed. A byte check ran the `starter`, `decision_ticket`,
  `continuous_game_loop`, `military_starter`, and `ming_fiscal_starter`
  examples on 0.28.0 code with `im` and with `imbl`: their outputs,
  checkpoint hashes included, were identical, except that
  `ming_fiscal_starter` prints the path of the trace folder it writes, which
  differed between the two working trees. In the repository, the unit tests
  `controllers_commitment_encodes_as_the_btree_map_object` and
  `list_encodes_as_the_vec_sequence` pin the two forms the seam writes
  itself.

Formats: none change. Snapshot format 9, commitment format 9,
checkpoint/evidence-journal format 6, paged-checkpoint envelope format 7,
continuation checkpoint format 4, and state revision, admission cursor, and
exact replay revision format 3 all stay. No `&mut self` method is added to
`Canwu`, so `gated!` is unchanged.

Public API changes, old → new. All but the last are in `canwu-decision`.
`canwu-api` re-exports `DecisionState`; `DecisionArchiveReachability` and
`DecisionArchivePageKey` are public only from `canwu-decision`:

- `DecisionState::controllers`, a public field of type `im::OrdMap<String,
  Arc<DecisionControllerBinding>>` → a private field, read with
  `controllers(&self) -> impl ExactSizeIterator<Item = (&str,
  &DecisionControllerBinding)>` in ascending ID order. `controller(&str)` is
  unchanged.
- `DecisionState::tickets`, a public field of type
  `im::OrdMap<DecisionTicketId, Arc<DecisionTicket>>` → a private field, read
  with `tickets(&self) -> impl ExactSizeIterator<Item = &DecisionTicket>` in
  ascending ticket-ID order. `ticket(id)` is unchanged.
- `DecisionArchiveReachability::bucket_page_ids` and `blob_locators`:
  `im::OrdSet<String>` → `std::collections::BTreeSet<String>`. The JSON is the
  same ascending sequence.
- `DecisionState::decision_archive_bucket_page_ids()`:
  `&im::OrdMap<DecisionArchivePageKey, String>` → `impl
  ExactSizeIterator<Item = (DecisionArchivePageKey, &str)>` in ascending key
  order.
- `DecisionState::required_archived_dependency_page_keys()`:
  `Result<im::OrdSet<DecisionArchivePageKey>, _>` →
  `Result<BTreeSet<DecisionArchivePageKey>, _>`.
- `DecisionState::from_paged_checkpoint_root` and
  `from_paged_checkpoint_root_with_resident_pages`: the page directory
  argument, `im::OrdMap<DecisionArchivePageKey, String>` →
  `BTreeMap<DecisionArchivePageKey, String>`.
- `HolderLedgers::ptr_eq` (`canwu-knowledge`, re-exported by `canwu-api`) keeps
  its type but now returns `true` for two empty ledgers built apart: an
  `imbl` map that never held an entry has no root, and two missing roots
  compare as shared. A ledger never removes a holder, so an empty ledger has
  never held one. A clone still compares as shared until
  either side changes, and two equal non-empty ledgers built apart still do
  not.

No other public item changes type: the `im` collections in `canwu-sim` and
in the private fields of `canwu-knowledge`'s and `canwu-decision`'s iterators
were never public.

Dependencies:

- `canwu-core` is now the only crate whose manifest names the backend, behind
  a new `collections` feature, off by default. `canwu-decision`,
  `canwu-knowledge`, and `canwu-sim` turn it on and no longer depend on `im`.
  A crate that does not use the seam, such as `canwu-routing`,
  `canwu-transport`, or `canwu-event`, builds no collection backend and no
  MPL package.
- Out: `im` 15.1.0, `bitmaps` 2.1.0, and `sized-chunks` 0.6.5, with
  `typenum`.
- In: `imbl` 7.0.2 and `imbl-sized-chunks` 0.2.0, both MPL-2.0 (declared
  `MPL-2.0+`), which the project owner accepted by name. They are the only
  MPL packages in the graph, are used unmodified, and are listed with their
  source links in `docs/legal`. Also in: `archery` 1.2.3 (MIT), `safe_arch`
  0.7.4, and `wide` 0.7.33. `rand_core` moves from 0.6.4 to 0.9.5 and
  `rand_xoshiro` from 0.6.0 to 0.7.0; both are dependencies of the backend
  only. The root `Cargo.lock` locks 323 external packages (322 before).
- The minimum supported Rust version stays 1.88: `cargo check --workspace
  --all-targets` on 1.88.0 passed on 2026-12-05.

Measured cost (release builds on one Windows x86-64 machine with 16 logical
CPUs, on 0.28.0 code: `im` 15.1.0 at `183ab38` against the same code with the
seam and `imbl` 7.0.2 at `0443661`, base and after interleaved per profile;
reports
`benchmarks/baselines/2026-12-05-<profile>-0.28.0-{im,imbl}-{elapsed,allocations}.json`
for `paged-record`, `keyed-draw`, `knowledge-ledger`, `continuation`,
`record-write`, and `fiscal-world` with the `world` preset):

- No allocation count rises by more than 10 %, and the bench process's peak
  working set, sampled outside the reports, is the same or lower in every
  profile (the `world` fiscal preset: 11.19 → 10.91 GB).
- Elapsed medians are mostly the same or faster: live boundaries with keyed
  draws 1–24 % faster at 11 of 12 scales (the twelfth moved only in its
  median, not its minimum), the `world` fiscal preset 1.8 % faster (geometric
  mean), continuation writes and restores at most 6 % slower (−11 … +6 %).
- One path is slower: restoring a knowledge-ledger snapshot that holds many
  records takes about 10 % longer, 745 → 827 ms with 16,384 held records (a
  62 MB snapshot) and 3.49 → 3.82 s with 65,536 (262 MB). With 2,048 held
  records the difference is 1 %.
- The figures predate the seam's own `retain`, which changed only
  `PersistentList::retain`; they were not measured again.

Upgrade notes:

- **Pin `=0.30.0`** for `canwu-api` and every extension, and write fresh
  saves with 0.30.0; nothing from 0.29.0 loads.
- A host that read `decisions.controllers` or `decisions.tickets` as a map
  calls `controllers()` or `tickets()` and iterates, or looks one up with
  `controller(id)` or `ticket(id)`. Both iterators are in ascending ID order,
  the order the maps had, and report their length. Collect into a `BTreeMap`
  if you need a map.
- A host that read `DecisionArchiveReachability`, or the results of
  `decision_archive_bucket_page_ids()` or
  `required_archived_dependency_page_keys()`, as `im` collections reads std
  sets and an iterator instead. A host that built the page directory for
  `from_paged_checkpoint_root` passes a `BTreeMap`.
- A host that compared two empty `HolderLedgers` with `ptr_eq` to tell
  whether they were built apart compares something else; the answer is now
  `true`.
- A host that named `im` types only to hold these values can drop its own
  `im` dependency.
- Do not depend on `canwu_core::collections`. It is for Canwu's own crates
  and may change in any release.

Known limits:

- `PersistentList::retain` clones every kept element into a new list when it
  drops any, so the result shares nothing with a clone of the list before.
  Keeping every element is free.
- `PersistentList::ptr_eq` never reports sharing for a list held inline (one
  that never grew past a few elements, or that `clear` or a `retain` rebuild
  left that small), even with its own clone, and two empty lists may report
  sharing whatever their history. No engine code asks a list whether it
  shares.
- The fault behind `imbl` 7.0.2's `Vector::retain`, `sort`, `sort_by`, and
  `focus_mut` (`Chunk::as_mut_slice_ptr` of `imbl-sized-chunks` 0.2.0) is
  not fixed upstream; 7.0.2 was the newest `imbl` on 2026-12-05. The seam
  forwards none of these four methods, and every list method it does offer
  passes the differential tests on popped lists; a crate that uses `imbl`
  directly gets no such guard.
- Restoring a snapshot that holds a large knowledge ledger is about 10 %
  slower (see "Measured cost" above).

Version 0.29.0 is a pre-1.0 minor release with one package: a movement whose
first leg starts part-way along its connection, with places typed as a node
or a point on a connection, and a hold that now stops a leg under way where
it stands (`canwu-routing`, `canwu-transport`, `canwu-movement`, `canwu-api`:
downstream gap G-133). No persisted format number changes. One behaviour
changes for every movement, with or without a start point: a `DelayLeg` hold
of a leg under way now delays
the leg's arrival by the time held, so a held leg can arrive later than it did
under 0.28.0 (see "The semantic change" below). The plugin
semantic hash of `canwu-movement` and the hash of its movement report
knowledge schema change, so every checkpoint hash of a run that registers
`MovementPlugin` changes. `TRANSPORT_SEMANTIC_VERSION` moves to
`canwu-transport.v7`, a label that nothing hashes. The release is
source-incompatible. `RoutingRequest` gains the public field `start`,
`RouteLeg` the public field `start_bp`, `MovementLegHoldV1` the public fields
`frozen_bp` and `remaining`, and `MovementOrderRecordV1` the public field
`stopped_bp`, so a struct literal of any of them no longer compiles.
`TransportExecution::current_endpoint` is now an `Option<RoutePlace>` (it was
an `Option<String>`), and the movement report's places
(`MovementReportV1::origin` and `last_known_endpoint`, and
`MovementLegObservationV1::from`) are now typed as `RoutePlace`. So pin
`=0.29.0` and write fresh saves;
nothing written by 0.28.0 loads.

**A movement whose first leg starts mid-connection, places typed as a node or
a point on a connection, and a hold that stops a leg under way
(`canwu-routing`, `canwu-transport`, `canwu-movement`, `canwu-api`: downstream
gap G-133).** The proposal `docs/proposals/mid-connection-leg-start.md`, this
entry, the rustdoc, and the `DelayLeg` bullet and "Starting mid-connection"
section of the `canwu-movement` README are the contract.

The semantic change, which applies to every held leg under way:

- **Under 0.28.0** a `DelayLeg` hold of a leg already under way replaced the
  leg's arrival with the hold's `until`. A hold whose `until` was before the
  leg's scheduled due (its actual departure plus its planned duration, the
  arrival planned for it) was refused, so it changed nothing.
- **From 0.29.0** the same hold stops the leg at its present point when it
  settles. The leg stands there until `until`, then walks the rest at the
  planned pace: arrival = `until` + (planned minutes − minutes walked before
  the hold). The minutes left are never prorated again from the point.
- **Every leg, not only mid-connection starts.** The rule applies to any
  departed leg on any connection, whether or not its plan has a start point.
- **A hold now delays the arrival by the time held**, which is `until` minus
  the time the hold settled. A host that sized a hold as "until the new
  arrival" now sees the leg arrive later, by the planned minutes the leg had
  left. Example: a 10-minute leg departs at 10 and is held at 12 until 40.
  Under 0.28.0 it arrived at 40. Now it stands at 2,000 basis points until 40
  and arrives at 48.
- **`until` may be any time from the settling boundary on**, also before the
  scheduled due. Such a hold is now applied; 0.28.0 refused it.
- **Later holds.** A hold set while the leg stands keeps the point and the
  minutes left. A hold set after an earlier hold's `until` has passed, while
  the leg walks again, stops it where it has walked to.
- **A hold that reaches the node applies at the node.** A hold set once the
  leg has walked all its planned minutes holds it at the connection's `to`
  node until `until`. `MovementState::present_place` reads that node, never
  9,999. Such a hold must settle in the boundary of the arrival, before it.
  An operation acts before a due packet admitted in the same boundary, but a
  command's operation settles in the boundary after the command's own, so a
  command sent for the arrival's instant acts after the leg has arrived and
  is rejected. An incident queued for that instant acts before the arrival.
- **A hold of a leg that has not departed is unchanged**, in behaviour and in
  bytes.

The hold's new persisted fields are optional and omitted from JSON when
absent, so every existing record keeps its bytes:

- `MovementLegHoldV1::frozen_bp: Option<u32>`: the point the hold stops the
  leg at, in basis points of the leg's connection from the connection's own
  `from` node (10,000 when the leg had reached its node).
- `MovementLegHoldV1::remaining: Option<SimDuration>`: the planned minutes the
  leg walks after `until`.
- `MovementOrderRecordV1::stopped_bp: Option<u32>`: the point the current leg
  had reached when it failed while it carried a hold under way. The hold ends
  at the failure, so without this field the point would be lost. A reroute or
  the close of the execution clears it.

A hold of a leg under way carries both hold fields; a departure hold carries
neither. The new `MovementLegHoldV1::held_due()` is the due a hold sets:
`until` plus `remaining`. On an arrival hold `until` is therefore when the leg
walks on, not when it arrives. `extension()` now measures from `held_due()`,
so with `retime_later_legs` it is the arrival's delay that moves
`schedule_shift` and the later legs' booking windows.

The rest of the package is the start point. Before 0.29.0 every route leg ran
node to node. A traveller who had to leave from part-way along a connection
was planned from one of the connection's nodes, so every reader placed it at
that node from departure, and a reroute before any failure restarted there.

What changed:

- **A plan's first leg may carry a start point.** `RouteLeg::start_bp` counts
  basis points along the leg's own connection from the connection's `from`
  node; `CONNECTION_BASIS_POINTS` (10,000) is its `to` node. A `start_bp` of 0
  is an ordinary leg and is omitted from JSON. Only the first leg of a plan
  may carry one. `RouteLeg::from` still names the connection's node, not where
  the traveller stands; `RouteLeg::start_place()` gives that.
- **The planner prorates once.** A host plans with `RoutingRequest::start`, a
  `RouteStart { connection, start_bp }` whose connection must leave the
  request's `origin`, and with the network's full minutes. The first leg takes
  `ceil(full × (10,000 − start_bp) / 10,000)` minutes, where `full` is the
  connection's whole traversal at the leg's departure, after any edge
  condition adjusts it. The arithmetic is exact integers in `u128`, and a
  part-minute rounds up. The search then continues from the connection's `to`
  node at that leg's arrival, so `FifoDijkstraV1`, `BoundedLabelCorrectingV1`,
  and a compiled `RoutingIndex` plan alike. Nothing downstream prorates again:
  transport and movement time a leg by its planned duration, as before.
- **A start at 0 is no start.** `RoutingRequest::effective_start()` reads a
  `RouteStart` whose `start_bp` is 0 as `None`. `plan_route`,
  `RoutingIndex::plan_route`, and both `RoutingCache` keys use it, so such a
  request has the plan, the plan digest, and the cache key of a request
  without `start`. The connection it names is neither pinned nor checked, even
  when it is unknown or does not leave the origin.
- **The execution's endpoint is the point from installation.**
  `TransportExecution::current_endpoint` is an `Option<RoutePlace>`.
  Installing an itinerary sets it to the first leg's `start_place()`. So an
  execution whose first leg starts mid-connection reads `OnConnection {
  connection, bp }` from installation, also while it waits for its planned
  departure, until the leg arrives; then it reads `Node(to)`. The endpoint
  never reads either node before that. The movement itself waits at the point
  until the leg departs and then walks on (see "The present point").
- **Reports name the point.** `MovementReportV1::origin` and
  `last_known_endpoint` and `MovementLegObservationV1::from` are `RoutePlace`.
  `origin` keeps the point for the movement's life. `last_known_endpoint` is
  the node of the latest arrival the observer sees, or else the origin. Once
  any itinerary revision the observer sees has started mid-connection, the
  place where the latest revision it sees starts replaces that node when the
  revision was installed after the latest visible arrival. That place is the
  point, or the node a later reroute leaves from. A movement that never stood
  on a connection keeps the node-only reading and its bytes.
- **A node place keeps its bytes.** `RoutePlace` is an untagged enum. `Node`
  encodes as the bare id string, exactly as the `String` and `RoutingNodeRef`
  fields did. `OnConnection` encodes as `{"connection": .., "bp": ..}`, with
  `bp` in the connection's own frame, and refuses any other field, so strict
  loading cannot read a mixed object as either arm.
- **The present point.** `MovementState::present_place(execution, at)` says
  where a movement stands at `at`, a time no earlier than the latest operation
  on it:
  - until its current leg departs, the execution's endpoint;
  - while the leg is under way, `start_bp + floor((10,000 − start_bp) ×
    walked / D)`, where `D` is the leg's planned (prorated) duration and
    `walked` is the minutes walked, clamped to `0..=D`: the time since the
    actual departure, or, after a hold's `until` has passed, the minutes
    walked before the hold plus those since its `until`. Progress floors, so
    the point is never ahead of the traveller;
  - from when a hold under way settles until its `until`, the point the hold
    stopped the leg at;
  - short of arrival the point is capped at 9,999, one basis point from the
    node, except under a hold at the node, which reads the node;
  - after the leg failed under way, the point it had reached at the failure:
    `stopped_bp` when the leg carried a hold under way, else the point at the
    failure time.

  A point of 0 reads as the leg's `from` node and 10,000 as its `to` node.
- **A reroute leaves from where the movement stands**, as `present_place`
  reads it at the reroute:
  - A departed leg must still arrive or fail before a reroute. A leg under
    way is therefore rerouted in two steps at the same instant: `FailLeg`,
    which carries the host's cause, then `Reroute`. No instant is spent at a
    node.
  - Standing at a node with no leg failed on the way, the replacement's first
    leg leaves that node with no start point, as before.
  - Standing mid-connection, the replacement's first leg starts on the same
    connection at the same point, or on the reversed connection (the one
    whose `from` and `to` are swapped) at 10,000 minus it. This holds for a
    movement that still waits at its start point, and for a mid-connection
    start after a leg failed on the way, where the point is the one the
    failed leg reached.
  - After a leg failed on the way, a replacement may still start at any
    node, as before.
  - Anything else is refused as `start_point_mismatch` (below).
- **A reroute moves the endpoint.** A reroute whose first leg starts
  mid-connection moves `current_endpoint` to that point. One whose first leg
  leaves a node moves the endpoint to that node when the movement has stood
  on a connection: it stands on one, or an earlier itinerary started
  mid-connection, also when that itinerary's first leg has since reached a
  node. The movement then stands at the node, `present_place` and the
  reports' `last_known_endpoint` read it, and a further reroute from that node
  is accepted. An execution that never stood on a connection keeps its
  endpoint, as before 0.29.0, and its bytes.
- **Refused start points are recorded rejections.** At order admission the
  movement lifecycle checks the start points before the order's other
  validation, and a reroute checks them with the replacement's plan. Each
  refusal is a `Rejected` outcome of the operation key with its own code
  (below). The command is accepted and the boundary settles; none fails a
  boundary or produces `InvalidDomainRecord`.
- **Routing and transport refuse with typed values, not text.**
  `plan_route` returns `RoutingError::StartRefused(LegStartRefusal)` for a
  `start_bp` at or above 10,000, and
  `RoutingError::InvalidStart(InvalidRouteStart)` for a start on a connection
  the network does not hold (`UnknownConnection(id)`) or one that does not
  leave the origin (`NotFromOrigin(id)`). `install_initial_itinerary` and
  `reroute` return `TransportError::LegStart(LegStartRefusal)`, and
  `MovementOrder::validate` returns
  `MovementOrderError::LegStart(LegStartRefusal)`.
- **Restore re-checks every point.** The runtime validator, which phase 8 and
  restore both run, now checks:
  - the start points of every persisted itinerary revision;
  - an `OnConnection` endpoint: `bp` within 1..=9,999, equal to the active
    revision's first-leg start place, with that leg not yet arrived and
    `current_leg_index` 0;
  - a hold of a departed leg: an arrival hold with both `frozen_bp` and
    `remaining` (one without them is refused), `remaining` between 0 and the
    leg's planned duration, `frozen_bp` equal to `point_on_leg` after the
    planned minutes less `remaining`, and the pending arrival due equal to
    `until` plus `remaining`;
  - a departure hold: neither field, and `until` no earlier than the
    departure it replaced;
  - `stopped_bp`: only on the current leg, failed after departing, between
    the leg's `start_bp` and the point it would have reached unheld at the
    failure, and never above 10,000.

  Each failure is a corrupt record, not a refused operation: a
  `MovementErrorCode::InvalidState` error, which reads as
  `ErrorCode::InvalidDomainRecord`.
- **Correspondence is unchanged.** `canwu-correspondence` reroutes a carrier
  from its execution's endpoint node. Its requests never set a start, so the
  endpoint is always a node; an `OnConnection` endpoint is reported as an
  invalid record, never misread as a node. Its semantic hash does not move.

What keeps its bytes:

- A `RoutingRequest` without a start and its `RoutingCache` key; a `RouteLeg`
  and a `RoutePlan` whose `start_bp` values are all 0, and their plan digests.
  `ROUTING_ALGORITHM_VERSION` stays `canwu-routing.v2`: a plan without a start
  is the same plan.
- A `TransportExecution` whose endpoint is a node, so every existing
  correspondence and movement runtime record. A node-start reroute of an
  execution that never stood on a connection leaves the endpoint as it was.
- A departure hold, and an order record without a stopped point.
- A movement report whose places are all nodes and whose hold, if any, is a
  departure hold. The report knowledge schema id stays at version 1.
- Snapshot, continuation checkpoint, and journal formats: no format number
  moves.
- Within one build, a run planned with a start at 0 has the same checkpoint
  hash as the same run planned without a start.

What moves besides the two hashes: the arrival time of any leg held under
way, and the bytes of a hold under way and of an order record with a stopped
point, which carry the new fields.

New public items:

- `canwu-routing`: `RoutingRequest::start`,
  `RoutingRequest::effective_start()`, and `RouteStart`;
  `RouteLeg::start_bp` and `RouteLeg::start_place()`;
  `RoutePlace` (`Node`, `OnConnection`) with `node()` and `on_connection()`;
  `ConnectionPoint`; `CONNECTION_BASIS_POINTS`; `LegStartRefusal` (`EmptyLeg`,
  `OutOfRange`, `NotFirstLeg`) with `as_str()`; `InvalidRouteStart`
  (`UnknownConnection`, `NotFromOrigin`); `check_start_bp`,
  `check_leg_starts`, `prorated_leg_duration`, and `point_on_leg`;
  `RoutingError::StartRefused(LegStartRefusal)` and
  `RoutingError::InvalidStart(InvalidRouteStart)`.
- `canwu-transport`: `current_endpoint: Option<RoutePlace>`;
  `TransportError::LegStart(LegStartRefusal)` and
  `MovementOrderError::LegStart(LegStartRefusal)`.
- `canwu-movement`: `MovementState::present_place`; the four
  `MovementErrorCode` variants below; the report places as `RoutePlace`;
  `MovementLegHoldV1::frozen_bp`, `remaining`, and `held_due()`;
  `MovementOrderRecordV1::stopped_bp`.
- `canwu-api` re-exports every `canwu-routing` item above.

The four refusal codes (`MovementErrorCode`, with the wire name and the
`ErrorCode` each maps to through `From<MovementError> for CanwuError`):

- `StartPointEmptyLeg`, `start_point_empty_leg`, `ValueOutOfRange`: the first
  leg's `start_bp` is exactly 10,000, so the leg would be empty
  (`LegStartRefusal::EmptyLeg`).
- `StartPointOutOfRange`, `start_point_out_of_range`, `ValueOutOfRange`: the
  first leg's `start_bp` is above 10,000 (`LegStartRefusal::OutOfRange`).
- `StartPointNotFirstLeg`, `start_point_not_first_leg`, `InvalidPayload`: a
  leg other than the plan's first has a `start_bp` above 0
  (`LegStartRefusal::NotFirstLeg`). A range refusal on the first leg comes
  first.
- `StartPointMismatch`, `start_point_mismatch`, `InvalidPayload`: a reroute's
  first leg does not start where the movement stands. With no leg failed on
  the way, that is a movement standing mid-connection whose replacement
  leaves a node or another point, and a movement standing at a node whose
  replacement starts mid-connection. After a leg failed on the way, it is a
  mid-connection start that is not the point the failed leg reached. A
  replacement that leaves the wrong node, for a movement standing at a node
  with no failed leg, keeps its old code, `invalid_operation`.

Upgrade notes:

- **Re-size every `DelayLeg` on a leg under way.** `until` is now when the
  leg walks on, not when it arrives. To delay an arrival by some minutes, hold
  for that many minutes: `until` = now + the delay. A host that passed the
  wanted arrival as `until` now passes the wanted arrival minus the planned
  minutes the leg has left; otherwise the leg arrives that much later.
- **Lift a hold under way with `until` = now.** The leg walks on at once and
  arrives after the minutes it had left. Under 0.28.0 the lift was `until` =
  the scheduled due, which is still how a departure hold is lifted.
- **Read a held arrival from `MovementLegHoldV1::held_due()`**, not from
  `until`.
- A hold of a leg under way whose `until` is before the scheduled due is no
  longer refused. Code that relied on that rejection checks the time itself.
- Add `frozen_bp: None, remaining: None` to every `MovementLegHoldV1` literal
  and `stopped_bp: None` to every `MovementOrderRecordV1` literal.
- Add `start: None` to every `RoutingRequest` literal and `start_bp: 0` to
  every `RouteLeg` literal. Neither struct has a `Default`.
- An exhaustive match on `MovementErrorCode`, `RoutingError`,
  `TransportError`, or `MovementOrderError` adds the new arms.
- Code that read `current_endpoint` as a string reads
  `.as_ref().and_then(RoutePlace::node)`, and decides what an `OnConnection`
  endpoint means for it if its plans can start mid-connection.
- Code that reads a movement report handles both arms of `origin`,
  `last_known_endpoint`, and a leg's `from`. In JSON a node is still a string;
  a point is an object.
- To start a movement mid-connection, plan with `RoutingRequest::start` and
  the network's full minutes. Do not shorten the connection yourself: the
  planner prorates. A hand-built plan prorates its first leg with
  `prorated_leg_duration`.
- To reroute a leg under way, read `MovementState::present_place` at that
  instant, plan with a `RouteStart` on the same connection at the same `bp`
  or on the reversed connection at `10,000 − bp`, then send `FailLeg` and the
  `Reroute` at that same instant. Take the point from `present_place`, not
  from your own progress arithmetic: the reroute check compares it exactly.
- For a start at a node, leave `start` as `None`. A `start` with `start_bp` 0
  is the same request.
- A run that registers `MovementPlugin` gets new checkpoint hashes. Records
  without points, holds under way, or stopped points keep their bytes.

Known limits:

- A hand-built plan must prorate its first leg itself. The executors have no
  network, so they check only the start point's range and position, not that
  the planned times were prorated.
- The first leg carries the connection's whole risk and resource cost; they
  are not prorated.
- A start mid-connection still obeys the connection's timetable: `Departures`
  slots, `Recurring` offsets, closures, and the availability window apply as
  for a whole traversal, so a traveller already on the connection waits at
  its point for the next slot or for a closure to end.
- Under an edge condition the per-mille adjustment rounds up first and the
  proration rounds up after it, which can be one minute above a single exact
  rounding.
- The movement plugin does not hold the network, so the reversed connection
  is the one whose `from` and `to` are swapped among the execution's planned
  legs. A second connection between the same two nodes in that direction
  matches as well.
- A failed leg leaves `current_endpoint` where it was (the itinerary's start
  point, or the last node); only `present_place` gives the failure point. A
  report's `last_known_endpoint` likewise names a start point, a reroute's
  start, or an arrival, and does not follow a point a hold stopped the leg at.
- An ordinary leg of zero minutes reads `OnConnection` at 9,999 between its
  departure and its arrival at the same instant.
- `RoutePlace` is the workspace's first untagged enum. It needs a
  self-describing format, `serde_json::from_str` fails on `bp` when
  `arbitrary_precision` is enabled by feature unification, and a mismatch
  reports serde's generic "did not match any variant".
- A plan-chain error on restore still maps through `InvalidOperation`
  (`InvalidPayload`), as before; only the point checks above are
  `InvalidState`.
- The search's step record grows from 48 to 56 bytes for the start point. No
  before-and-after figure from `examples/routing_scale.rs` was taken.

Semantic hashes (BLAKE3, lowercase hex, of one line, with one space after each
comma, colon, and semicolon).

- `canwu-movement` plugin semantic hash (`MOVEMENT_SEMANTIC_HASH`):
  `e01d702b…826f` →
  `e9a010dbb723fd69e5ed15ffefacd84924b3e108d485193da3d4204bd4bf18b8`, of `canwu-movement plugin semantic hash
  0.29.0: a plan's first leg may start at a point on its connection, refused
  at its far end, beyond it, or on a later leg with its own code; a movement
  stands at that point from installation; a reroute leaves from where the
  movement stands, a point on a connection included, and once it has stood on
  a connection a node-start reroute moves it to that node; a hold of a leg
  under way freezes it at its present point until the hold ends and delays
  its arrival by the minutes held, on every leg`.
- `canwu-movement` movement report knowledge schema hash: `33d6f3ab…ed28` →
  `6b8c8a038640b5d9bb927e6348c02c5ea17d56cebcd4c8c3b5968dcc49b2088a`, of `canwu-movement movement_report knowledge schema 0.29.0:
  MovementReportV1 origin and last_known_endpoint and MovementLegObservationV1
  from are RoutePlace, a node id or a point on a connection; MovementLegHoldV1
  frozen_bp and remaining`.

Version 0.28.0 is a pre-1.0 minor release. Its changes come from two engine
findings, each described below under its own lead: ended external completion
participants retire to the archive, through an archive queue when the archive
candidates are full (`canwu-resource`, `canwu-production`,
`canwu-force-supply-reference`: engine finding E-50); and a completion lease's
other grants expire with it (`canwu-resource`: engine finding E-70). No
persisted format number changes. The plugin semantic hashes of
`canwu-resource`, `canwu-production`, and `canwu-force-supply-reference`
change, so every checkpoint hash of a run that registers one of them changes.
The release is source-incompatible: `ResourceState` gains the public field
`terminal_archive_waiting`, and `ExternalCompletionParticipantBookV1::grants`
now holds live participants only. So pin `=0.28.0` and write fresh saves;
nothing written by 0.27.0 loads.

**Ended external participants retire to the archive, through an archive queue
(`canwu-resource`, `canwu-production`, `canwu-force-supply-reference`: engine
finding E-50).** The proposal
`docs/proposals/external-participant-retirement.md`, this entry, the rustdoc,
and the "The archive queue" and "For hosts" sections of the `canwu-resource`
README are the contract.

What changed:

- **An ended participant leaves the live book.** The operation that ends a
  participant (a completion, a release, an expiry, or a rejected prepare)
  moves it from `ExternalCompletionParticipantBookV1::grants`, which now holds
  live participants only (held, prepared, consumed), to `terminal_grants`, and
  it is archived as a completed one is, under the unchanged key
  `ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition)`
  and the unchanged record `ResourceTerminalArchiveRecordV1` with payload
  `ExternalCompletionParticipant(ExternalCompletionParticipantGrantV1)`.
  Released, expired, and rejected participants now add one archive record
  each, and so does a participant completed by a resource `Consume` with no
  report reservation, which 0.27.0 left in `terminal_grants` for good.
  0.27.0's cap of 1,024 ended participants is gone.
- **Endings never wait for room.** When the archive candidates are full, the
  ended participant's record and the outcome of its step wait in the new
  persisted queue `ResourceState::terminal_archive_waiting` (serde default,
  omitted when empty), and archive commits promote them oldest first. A queued
  record archives under the same key, with the `terminal_sequence` taken at
  its end. Back-pressure applies at entry only: once granted, no participant
  step is skipped or deferred for candidate or hot-outcome room; only
  `root_limit` can skip one.
- **Participants reserve no room.** 0.27.0 reserved `recipe.receipts`
  hot-outcome slots for each live participant, an effective limit of about 512
  live participants at the canonical limits. Now only active local leases
  reserve room (their recipe's receipts, as candidate and hot-outcome slots),
  and a completed participant awaiting a report reserves nothing.
- **New grants wait at two bounds.** Live participants, completed participants
  awaiting a report, and waiting participant records together stay at most
  1,024 (`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`), and that count plus one,
  times 5, plus the waiting outcomes stays at most 5,120. A grant stopped at a
  bound is skipped `archive_backlog` when archive commits alone make room, and
  `reserved_capacity` when reports must settle or local leases end first.
  While records wait, every other operation that needs a free slot,
  observation heads included, is skipped `archive_backlog` (or deferred) until
  commits drain the queue; an observation head is skipped, not deferred, and
  its provider sends it again when room returns.
- **A resource `Consume` that completes a participant is ordinary work**, not
  an ending: it adds consumption, fulfilment, and demand-closure records and
  is measured for room. A `CompleteExternalParticipant` sent after it under
  the same operation key, as the grain reference does, is an applied no-op.
- **External expiries no longer wait behind a local one.** A local lease
  expiry skipped for room no longer holds back the external expiries due at
  the same instant: the expiry tick schedules a successor carrying
  `"external_only": true`, and the next applied archive commit retries the
  local expiry. `resource_completion_expiry_tick_v1` is a public ingress, so
  any sender may queue such a tick; it only asks for part of the tick's work.
- **Late steps.** After the archive commit, a late release, prepare, or
  consume is an ingress skip `failed_settlement_checks` with no outcome, and
  its key stays free. A late `CompleteExternalParticipant` after the archive
  commit has no ingress check: it is a recorded `not_found` refusal that
  spends its key (in 0.27.0 it always applied). While the record waits or
  awaits its reports, a late step needs no room and its outcome queues: a
  release is an applied no-op; a prepare of a participant never prepared is
  `version_conflict`, and of one that was prepared `IdempotencyConflict`
  (`operation_key_taken` at ingress). A resend of a step whose outcome waits
  returns that outcome.
- **Direct book calls on an ended participant.** `grant` returns
  `IdempotencyConflict` ("already terminal"; 0.27.0 returned the participant).
  `complete` on a released, expired, or rejected participant returns
  `IdempotencyConflict` with another key and `InvalidLifecycle` with the same
  key; on a completed one it returns `Ok` with the same key. `release` is a
  no-op. `install_run_budget` refuses only while live participants exist.
- **Production and force supply.** `canwu-production`'s
  `AcknowledgeParticipantReleased` accepts a `Rejected` participant from
  `Held`, and its acknowledgements read the participant through the resolver
  (queue, hot record, then archive). `canwu-force-supply-reference` reads
  through the resolver too and can acknowledge a `Completed` participant.

New public items:

- `external_completion_participant_in_view(view, acquisition)` and the host
  reader `resource_external_completion_participant(run, store, acquisition)`,
  which read the live root (queued records included), the hot bucket, then the
  archive; an `Err` (`invalid_archive`) fails the caller's boundary.
-
  `ExternalCompletionParticipantBookV1::ended_without_completion(acquisition)`.
- `ResourceState::terminal_archive_waiting`.
- `MAX_QUEUED_OUTCOMES_PER_EXTERNAL_PARTICIPANT` (5) and
  `MAX_WAITING_RESOURCE_OUTCOMES` (5,120).
- `computed_identity_evidence` also declares the exact evidence of waiting
  outcomes.

New validation rules: an ended participant in `grants` is invalid; each
`terminal_grants` entry is exactly one of awaiting its reports, an archive
candidate, or waiting for archive room; the queue holds only participant and
outcome keys, unique, never candidates, at most 1,024 + 5,120 entries; waiting
participants stay within 1,024 and waiting outcomes within 5,120
(`InvalidDefinition`). A 0.27.0 root that holds an ended participant in
`grants`, or a participant completed by a `Consume` with no report
reservation, does not load.

Upgrade notes:

- `ExternalCompletionParticipantBookV1::participant(acquisition)` reads live,
  then waiting or hot terminal records, never the archive: after an archive
  commit it returns `None` for that participant. A host or plugin that checks
  for an earlier participant uses `external_completion_participant_in_view` or
  `resource_external_completion_participant`; otherwise a new grant is refused
  for its spent key (`IdempotencyConflict`).
- Commit the archive while `ResourceState::terminal_archive_waiting` is not
  empty, not only on a hot-record threshold, or the `archive_backlog`
  back-pressure on new grants never lifts. `hot_terminal_records()` leaves
  queued records out, so a host that schedules commits from it alone never
  sees the queue. 1,000 endings make 1,001 records: about four or five commits
  at 256 candidates.
- `ResourceState` is not `#[non_exhaustive]`: a struct literal or an
  exhaustive pattern over it no longer compiles.
- Code that read ended participants from `grants` reads `terminal_grants` or
  the readers above.

Known limits: the economy reference's own book still grows; production keeps
`completion_acquisitions`; the archive grows with every ended participant; no
end-to-end test covers a rejected acknowledgement, or promotion after a
production output batch; a participant step can still skip as `root_limit`; a
local lease expiry is still measured and can skip for room; a late step on a
participant whose record is a hot candidate can be skipped or deferred for
room.

**A completion lease's other grants expire with it (`canwu-resource`: engine
finding E-70).** E-70 was among the 0.27.0 known limits. This entry, the
rustdoc of `CompletionLeaseBookV1::expire_capacity`, and the test
`resource_lease_sibling_expiry.rs` are the contract.

- When one grant of a completion lease with several participants falls due,
  every other held or prepared grant of that lease expires at the same
  boundary. Their reserved units return and count in the acquisition's
  `refunded_units`; a prepared sibling frees only its own target locks. The
  boundary that 0.27.0 failed with "completion lease reserved totals do not
  reconcile" now settles.
- In effect a lease's deadline is its earliest grant's expiry. That was
  already so, since an `Expired` lease could not activate.
- The `Expire` outcome and its one receipt are unchanged.
- `CompletionLeaseBookV1::expire_capacity` now also returns those siblings,
  after the due grants (in due order; then lease by lease in acquisition id
  order, and participant order within a lease). Direct callers of the book see
  this; the force-supply reference's receipts do not change, since its book
  holds one grant per acquisition.
- E-70 changes no committed history: every affected run failed under 0.27.0.
  Its rule is named in the 0.28.0 resource semantic hash line.

Plugin semantic hashes (BLAKE3, lowercase hex, of one line, with one space
after each comma and colon):

- `canwu-resource`: `94e4ce5a…ebb2` →
  `b80ec39c40ed150550605ba7f48c66bcc33f60d0af9d4c7068b926dabd178dee`, of
  `canwu-resource plugin semantic hash 0.28.0: ended external completion
  participants retire to the archive, steps of participants the live root
  holds never wait and their records wait in an archive queue while the
  candidate room is full, participants reserve no room, new participants wait
  at the participant and outcome bounds, a local expiry skipped for room
  leaves external expiries running, an expiring lease's other external grants
  expire with it`.
- `canwu-production`: `2d49d7b5…30d0` →
  `540260536f51ee0cfed6de0a63e6bdf59a51355eda743c9a936f3c6357d2567f`, of
  `canwu-production 0.28.0 semantics: an ended resource participant is
  acknowledged from its terminal record, a rejected resource participant is
  acknowledged like a released one`.
- `canwu-force-supply-reference`: `2130b3d4…6548` →
  `002a18a5eb4fc0d2c8fd1fb0236b0d78c3159229ccbbdd8df24737beec837c67`, of
  `canwu-force-supply-reference 0.28.0 semantics: an ended resource
  participant is acknowledged from its terminal record`.

Version 0.27.0 is a pre-1.0 minor release. Its changes come from three
packages, each described below under its own lead: retiring and deleting
create-only records, with payload-free tombstones for every record kind
(`canwu-sim`, `canwu-api`, `canwu-ming-fiscal-reference`: downstream gap
G-117); releasing a rejected external completion participant
(`canwu-resource`: engine finding E-67); and ending a completion grant so
that it frees only the locks it owns, with new validation rules and the
refusal of a grant id that a live participant already uses
(`canwu-resource`, `canwu-economy-reference`: engine finding E-69). No
persisted format number changes and no plugin semantic hash changes. The
release is source-incompatible all the same: `CanwuRun` gains the required
method `kept_domain_record_version`, and the payload of a deleted record's
tombstone reads JSON `null`. So pin `=0.27.0` and write fresh saves; nothing
written by 0.26.0 loads.

**Retire and delete of create-only records, and payload-free tombstones
(`canwu-sim`, `canwu-api`, `canwu-ming-fiscal-reference`: downstream gap
G-117).** It has no proposal of its own: this entry, the rustdoc of
`DomainRecordMutationPolicy`, `DomainRecordLifecycle`,
`DomainRecordMutation`, `DomainRecord::decode_payload`, and
`Canwu::kept_domain_record_version`, and the domain record paragraph of
`docs/architecture.md` are the contract.

What changed:

- **The owner retires and deletes a create-only record.** The plugin that
  owns a `DomainRecordMutationPolicy::CreateOnly` kind may now `Retire` one
  of its records without a successor, at the record's current version (1
  for a record a boundary created, the authored version for an
  initial-scenario record), and `Delete` it after the retirement, at the
  version the retirement made, as for a versioned kind. Before 0.27.0 a
  create-only kind refused every mutation but `Create`, so a host could not
  carry out a retention rule of its own over such records. Canwu does not
  judge retention: when a record may go is the host's rule. `Update` is
  still refused (`InvalidDomainRecord`, "is create-only"), and so is a
  `Retire` that names a successor (`InvalidDomainRecord`, "cannot name a
  successor"). The owner check runs first, so another plugin's mutation is
  still refused with `UndeclaredStateWrite`. A boundary's `MutateRecord`
  directive, owner-authorized maintenance, and history replay all pass
  through the same check.
- **A refused successor is a boundary error.** Like the create-only `Update`
  refusal, it is an error that rolls the boundary back, not a recorded
  rejection: `MutateRecord` is the plugin's own directive, not external
  input, and has no recorded-rejection path. A plugin that wants a recorded
  refusal checks before it proposes the mutation.
- **Every tombstone is payload-free.** `Delete` now leaves a tombstone whose
  payload is JSON `null`, for every record kind, versioned kinds included.
  The tombstone is a new version of the record, one past the retired
  version. It keeps the record's reference, owner, and class, with the
  `Deleted { at }` lifecycle, so the identity still cannot be reused, and
  holds no references, as before. Before 0.27.0 it also kept the payload
  of the retired version, so deleting a record freed nothing. Record
  validation skips the payload schema for a deleted record only, and
  refuses a tombstone that holds anything but `null`. `Retire` still keeps
  the payload: the deleted payload stays in the retired version, which
  resolves while evidence keeps it.
- **Reading a version the run still holds.**
  `Canwu::kept_domain_record_version` and
  `CompactedCanwu::kept_domain_record_version` return the body and
  establishment time of an exact record version the run still holds: its
  record's current version, an initial-scenario version, or a superseded
  version that is retained or that a seal kept. `CanwuRun` gains the method
  as a required one. A seal keeps a superseded version that an active record
  declares as a payload-required dependency, if the version was declared
  while it was still current, retained, or pinned by an earlier declaration;
  for such a version the answer is the same on a sealed run, an unsealed
  one, a restore, and an exact replay. For any other superseded version it
  depends on what the run has sealed. A later declaration still commits with
  its boundary, but the next seal, release, or continuation checkpoint then
  fails with `ArchiveNotReady`. A consumer keeps reading evidence that its
  owner has since retired and deleted through this read.
- **Readers of the current version refuse the retired one.** A retirement
  makes a new current version, so after a retire a reader that requires the
  cited version to be current stops resolving the version a citation names:
  `replay_stable_domain_record_version` returns `None` for it, and
  `canwu-fiscal` refuses a pending receipt that cites it with
  `evidence_not_current`. A host retires cited evidence only after every
  consumer has settled.
- **The Ming fiscal reference validator.** `validate_ming_fiscal_reference`,
  which `restore_ming_fiscal_reference` and `replay_ming_fiscal_reference`
  also run, now resolves the evidence of every execution receipt through
  `kept_domain_record_version`, not `replay_stable_domain_record_version`.
  The receipt's ledger, while its request is in a hot book, or its settled
  bucket declares each cited version payload-required, so the version keeps
  its body and time through every seal and restore. The validator therefore
  accepts a settled receipt whose evidence the host has since retired or
  deleted; before 0.27.0 it required the cited version to be its record's
  current version. Evidence the run no longer holds fails with "Ming fiscal
  execution evidence of a receipt is not kept".

Formats and hashes: no persisted format number changes. The snapshot (9),
commitment (9), checkpoint and evidence-journal (6), paged-checkpoint (7),
continuation checkpoint (4), state revision, admission cursor, and replay
revision formats, every hash domain, and every plugin semantic hash are
unchanged, and so is the Ming reference adapter's version. What changes is
the value of a tombstone, so hashes change only in a run that deletes a
record: the deleted record's value bytes change, and with them its
record-page value and leaf, the domain-record commitment root, the state
and checkpoint hashes, and the hash of the deleting boundary. A run that
deletes no record is byte-identical apart from the engine version. Replay
rebuilds the same tombstone, because a recorded `Deleted` change replays as
a `Delete`.

What a load refuses:

- Every save written by 0.26.0 is refused by the version check
  (`UnsupportedSnapshotVersion`) before any record is checked, as at every
  release.
- A 0.27.0 save that holds a tombstone with a payload is refused with
  `InvalidDomainRecord`: the record-shape check runs on the save's records
  before the snapshot is validated, as for any malformed record.
- An initial scenario that holds a tombstone with a payload is refused with
  `InvalidDomainRecord`.

Source-incompatible changes: `CanwuRun::kept_domain_record_version` is a
new required method, so every type outside `canwu-api` that implements
`CanwuRun` must add it. In behaviour, the tombstones that `domain_record`,
`domain_records`, `domain_records_of_kind`, and `domain_record_page` return
and that `SimulationPlugin::validate_activation` receives now hold `null`,
and `DomainRecord::decode_payload` on a tombstone fails with
`InvalidDomainRecord` ("is deleted and has no payload to decode"), whatever
the payload type accepts; the owner's `Retire` and `Delete` of a create-only
record are admitted where they were refused; and after a retire the
current-version readers refuse the version a citation names.

Upgrading from 0.26.0, for hosts and plugin authors:

- **Pin `=0.27.0`** for `canwu-api` and every extension, and write fresh
  saves. There is no migration: nothing written by 0.26.0 loads.
- **Implement the new read.** A type of your own that implements `CanwuRun`
  adds `kept_domain_record_version`: `domain_record_version` for the
  reference, with `evidence_time` of that version, as both handles do.
- **Skip tombstones.** A `validate_activation` hook, and any code that
  decodes every record it reads, must skip the records whose
  `DomainRecord::is_deleted()` is true before it decodes a payload. The hook
  received tombstones before 0.27.0 too; their payload then still decoded.
- **Authored tombstones.** An initial scenario that seeds a deleted record
  gives it the payload `null`.
- **Retention.** To drop a create-only record, the owning plugin retires it
  with no successor and deletes it afterwards, and only after every consumer
  that cites its version has settled. A consumer that must keep reading the
  cited version declares it as a payload-required dependency from an active
  record while the version is still current or retained; a boundary then
  reads it through `domain_record_version` and a host through
  `kept_domain_record_version`, not through the current-version reads.
- **Successors.** Check before proposing a `Retire` with a successor on a
  create-only kind: the refusal fails the boundary.

Known limits:

- The memory and save gain covers records a boundary created. A retired
  and deleted initial-scenario record keeps its seeded payload in memory and
  in every save, because the continuation state carries the bound initial
  scenario.
- A version that an active record declares payload-required stays in
  memory while the declaration stands. That is by design: it is what the
  kept read answers from.
- The retired version holds the deleted payload until a seal or release
  drops it, as for any superseded version, and the deleting boundary's
  evidence holds it as the change's previous version.
- No first-party plugin retires or deletes a record of its own kinds, so
  inside Canwu the Ming validator's kept-evidence path is not exercised and
  has no test.

**Releasing a rejected external completion participant (`canwu-resource`:
engine finding E-67).** The defect predates 0.27.0; the 0.26.0 review of
G-120 found it.

What changed:

- **The release changes nothing.**
  `ExternalCompletionParticipantBookV1::release` now returns early for a
  `Rejected` grant, as it does for a `Released`, `Expired`, or `Completed`
  one. It returns the grant unchanged: the state stays `Rejected`, the
  revision does not move, the recorded rejection is kept, and the book's
  reserved units are not touched. Nothing leaks: rejecting the prepare
  already gave the units back and took the grant out of the expiry index,
  and a rejected grant holds no target lock, since only a prepare takes
  locks and a prepare is rejected only while the grant is `Held`.
- **The outcome is `Applied`.** A
  `ResourceCompletionOperationV1::ReleaseExternalParticipant` of a rejected
  participant now settles `Applied`, with the grant's reserved units as its
  quantity, as the release of an already released or expired participant
  does. Before 0.27.0 the release subtracted the units a second time. If the
  book held fewer reserved units than the grant, the operation was recorded
  as a `conservation_violation` rejection. Otherwise post-operation
  validation caught the under-count and the error left the settlement, so
  the boundary failed, against the rule that an expected refusal is never a
  failed boundary. The under-count was never committed.
- **The grant stays `Rejected`.** It does not move to `Released`: every
  reader already treats `Rejected` as terminal, and a move would overwrite
  the recorded rejection.

Formats and hashes: none changes, and no public item changes. The visible
change is the outcome of that one operation.

Upgrading: nothing to change. A coordinator may release a participant whose
prepare was rejected; it no longer needs to avoid that release.

Known limits:

- `canwu-production` still cannot record the end of a resource participant
  whose prepare was rejected: its terminal acknowledgement accepts
  `Completed`, `Released`, and `Expired` grants only. This predates 0.27.0
  and belongs with engine finding E-50; it is not fixed here.

**Ending a completion grant frees only the locks it owns
(`canwu-resource`, `canwu-economy-reference`: engine finding E-69).** The
defect predates 0.27.0; the review of E-67 found it.

What changed:

- **A grant frees only the locks it took.** A grant takes its target locks
  when it prepares. In `canwu-resource`, a release or an expiry now frees
  locks only when the ending grant was `Prepared`, and then only the locks
  it owns: the external participant book's `release` and `expire`, and the
  lease book's grant release, which serves `abort`, `cleanup_aborting`,
  `release_capacity`, and `expire_capacity`. A grant that never prepared
  frees none, whatever its id. A completion (the external participant book's
  `complete` and the lease book's `complete_grant`) still frees the consumed
  grant's locks, and now only the ones it owns. Before 0.27.0 each of these
  removed every lock on the ending grant's targets, whoever held it. A
  `Held` grant has taken no lock, but another grant that prepared may hold
  the lock on a target it names.
- **The outcome change.** Take two external participants granted on the same
  target. The first prepares and takes the lock. The second's prepare is
  refused (`version_conflict`, "already completion-locked"), so it stays
  `Held`. Before 0.27.0, a `ReleaseExternalParticipant` of the second, or
  its expiry by `ExpireExternalParticipants`, deleted the first one's lock:
  the first participant's `ConsumeExternalParticipant` was then refused
  (`version_conflict`), a third participant could prepare the same target,
  and the book still validated. Now the release and the expiry are `Applied`
  and leave the lock, the first participant's consume is `Applied`, and a
  third participant's prepare is refused as already locked.
- **A grant id names one live external participant.** A lock records the id
  of the grant that holds it, so a grant id must be unique among the
  participants that can still take or hold a lock: the live ones, `Held`,
  `Prepared`, or `Consumed`. A `GrantExternalParticipant` whose grant id a
  live participant of another acquisition already uses is now refused as a
  recorded rejection: `idempotency_conflict`, "external completion grant id
  is already used by a live participant". The refused request leaves no
  participant, and the live participant keeps its state and locks. This is
  the only request newly refused. The id of a participant that has ended
  (`Released`, `Expired`, `Rejected`, or `Completed`) may be reused, as in
  0.26.0: an ended participant has freed its own locks and cannot act
  again. A resend of the same request for the same acquisition still returns
  its grant. Before 0.27.0 the book accepted a second live participant under
  the same id, which could corrupt the first one's locks. The lease book
  already keyed its grants by id.
- **New validation rules.** `ExternalCompletionParticipantBookV1::validate`
  now requires every `Prepared` or `Consumed` grant to hold an exact lock on
  each of its targets, as the lease book's validation already did, and
  fails with `InvalidDefinition` ("prepared or consumed external participant
  grant is missing an exact target lock") otherwise. Before 0.27.0 it
  checked only that each lock named a prepared or consumed grant. A consumed
  grant is covered because it keeps its locks until it completes: consuming
  requires every lock to be the grant's own, and afterwards a release
  refuses the grant, an expiry skips it, and a prepare refuses a locked
  target. Validation also refuses a book in which two live participants
  share a grant id (`InvalidDefinition`, "two live external participants
  share a grant id"), and it resolves each target lock to the prepared or
  consumed participant with the lock's grant id, so an ended participant
  that shares the id is not taken for the lock's owner.
- **The lease book.** Releasing, aborting, cleaning up after an abort, or
  expiring a `Held` grant no longer removes the lock that another
  acquisition's prepared grant holds on the same target. The lease book's
  validation already refused a prepared grant without its lock, so before
  0.27.0 such a release left a book that failed its own validation instead
  of one that passed corrupted.
- **The economy reference.** `canwu-economy-reference` applies the same
  checks to its completion participants: a release or an expiry frees locks
  only when the participant was `Prepared`, and a completion, a release, and
  an expiry free only locks the participant owns. Its validation adds the
  same rules: every prepared or consumed participant holds its exact locks,
  no two live participants share a grant id, and a lock resolves to the
  prepared or consumed participant with its id. A restored state passes,
  because the crate rebuilds its locks from exactly the prepared and
  consumed participants.
  `EconomyReferenceStateV1::grant_completion_participant` refuses a grant id
  that a live participant of another acquisition uses, as a recorded
  `invalid_domain_record` rejection ("economy completion grant id is already
  used by a live participant"); an ended participant's id may be reused
  there too.
  `EconomyReferenceStateV1::release_completion_participant` also returns
  early for a `Rejected` participant, as E-67 does in `canwu-resource`;
  nothing in the crate sets a participant to `Rejected` today.

Formats and hashes: none changes. The persisted shapes of the external
participant book, the lease book, and the economy reference state are
unchanged, and no plugin semantic hash changes. The new rules refuse only
states the fixed code cannot produce. No public item changes. The visible
changes are in a run that releases or expires a held grant beside a prepared
one on the same target, where the prepared grant keeps its lock, so the
root and the later outcomes differ from those 0.26.0 recorded, and in a run
that requests an external participant grant under the grant id of a live
participant of another acquisition, which is now refused.

Upgrading, for hosts and plugin authors:

- **Grant ids.** A coordinating plugin, or the host that queues the request
  for it, must not reuse the grant id of a participant that is still live
  (held, prepared, or consumed). The id of a participant that has ended may
  be reused, as before. The first-party callers already keep ids apart: the
  production contract fixtures mint one per execution or project, and the
  economy reference's grain loop one per acquisition label and month.
- **Hand-built states.** A fixture or tool that builds an
  `ExternalCompletionParticipantBookV1` or an economy reference state by
  hand gives every prepared or consumed grant its exact target locks and
  every live participant its own grant id, or validation refuses the state.

Known limits:

- External participants that ended `Released`, `Expired`, or `Rejected`
  still stay in the book's `grants` for the run and count toward its bound
  of 1,024 grants (`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`), so a long run
  eventually refuses every new external participant with `limit_exceeded`.
  Reusing an ended participant's grant id does not remove that participant.
  This is the known limit filed as engine finding E-50 (see the 0.20.0
  known limits below); it predates 0.27.0 and is not changed here.
- Found in the review of this package, not yet confirmed, and filed for
  later: in a lease with several participants, one grant's expiry may retire
  its sibling grants without returning their reserved units.
  `expire_capacity` marks the whole acquisition `Expired` when one of its
  grants expires, and `retire_finished_leases` then removes every grant of
  an expired acquisition, including a sibling that is still `Held` or
  `Prepared` because it falls due at a later boundary, without subtracting
  that sibling's reserved units. The lease book's reserved total would then
  no longer reconcile at the next validation. It needs an acquisition whose
  participants' grants fall due at different boundaries. It predates 0.27.0,
  and this package does not change it.

Version 0.26.0 is a pre-1.0 minor release. Its changes come from two
packages, each described below under its own lead: the evidence release
without a segment (`canwu-sim`, `canwu-api`: downstream gap G-119), which
changes no persisted format or semantic hash, and run budget partitions in
live buckets with a host revision of the run budget (`canwu-resource`, with
`canwu-production` and two reference integrations: downstream gap G-120),
which changes the resource state and live bucket formats and four plugin
semantic hashes. Both are source-incompatible, so pin `=0.26.0` and write
fresh saves; nothing written by 0.25.0 loads.

**Evidence release without a segment (`canwu-sim`, `canwu-api`: downstream
gap G-119).** It has no proposal of its own: this entry and the rustdoc of
`CompactedCanwu::release_evidence`, `CompactedCanwu::seal_evidence`,
`EvidenceRelease`, and `ContinuationBase` are the contract.

What changed:

- **A release.** `CompactedCanwu::release_evidence()` (and
  `CompactedSimulation::release_evidence()`) drops the retained evidence to
  the settled cut as `seal_evidence` does: events, commands, and attempts up
  to the admission cursors and ingress, boundaries, and draws to their end,
  with the continuation closure (pending ingress, the causes of pending
  work, payload-required declarations, and the identity facts of declared
  versions and packets) pinned in memory, the request index, history flags,
  and time index extended, and requests past the outcome retention retired.
  It copies no record into a segment and encodes and hashes none into an
  archive index (in Canwu's seal profile the index is 2.3 s of a 3.3 s seal
  of 450,060 record changes, and dropping the segment another 0.7 s;
  `docs/proposals/paged-restore-budget-and-seal-cost.md`). It returns
  `Ok(Some(EvidenceRelease { start, end }))`, the cuts it released between,
  or `Ok(None)`, changing nothing, when nothing settled past the archived
  cut. A record version the closure does not pin is gone from the run, as
  after a seal. As after a seal, every later receipt, checkpoint hash,
  state hash, and continuation checkpoint is the one the run gets without
  the release.
- **What a release loses.** As after a seal, every read of retained evidence
  sees only evidence after the cut: `boundaries`, `events`,
  `outbox_entries`, `CanwuViewer::visible_changes_since`,
  `CanwuViewer::evaluation_traces`, `explain`, the bodies of record versions
  the closure does not pin, and `load_archived_evidence_segment`. Unlike a
  seal, a release leaves no segment to read that evidence back from, so the
  outbox delivery identities of the released boundaries are gone for good
  (`outbox_entries_for_segment` needs a segment).
- **Who releases.** A host whose saves are continuation checkpoints reads no
  segment, since the continuation checkpoint at a cut is the same for an
  unsealed, a sealed, a released, and a continuation-restored run. Such a
  host keeps no segment and releases where it would seal; the rustdoc of
  `seal_evidence` now says so.
- **The rule after a release.** A release ends the run's history at its cut,
  as a continuation restore at that cut does. The run drops its
  segment headers and archived evidence receipts; `continuation_base()`
  moves to the cut, with `continuation_hash: None` and the run's checkpoint
  hash; `sealed_evidence_cursor()` reads `None` until the run seals again;
  and `checkpoint`, `prepare_paged_checkpoint`, `snapshot_with_segments`,
  and `replay_journal_with_segments` return `HistoryUnavailable`. A later
  seal is allowed and starts a new segment chain at the release's cut, as
  the first seal after a continuation restore does: its segment's `start` is
  the release's `end`, it does not chain to segments sealed before the
  release, and it serves the run's archived-evidence reads
  (`archived_evidence_receipt`, `load_archived_evidence_segment`), not a
  restore or a replay. Seals and releases may alternate; each release moves
  the base to its own cut.
  Exact replay of a released run needs a full save written before its first
  release. A seal token prepared before a release is refused at commit
  (`StaleSealToken`).
- **Refusals.** A release is refused, and leaves the run unchanged, wherever
  a seal or a continuation checkpoint is refused: `ArchiveNotReady` when a
  dependency was declared after its evidence was sealed or released, and
  `PluginNotActive` while the plugin registry is not active.
- **The fiscal archive.** Because `sealed_evidence_cursor()` reads `None`
  after a release, `canwu-fiscal`'s `prepare_fiscal_archive` refuses no book
  with `UnsealedCitations` because of it, as after a continuation restore;
  once the run seals again, that seal's cut applies. No other first-party
  extension reads the sealed cursor, the segment headers, or the receipts:
  their boundaries read current records, replay-stable versions, the
  journal counters, and the pinned closure, which a release leaves as a seal
  does, so the law, correspondence, technology, resource, and production
  contracts read "a sealed run and its replay decide alike" for a released
  run too.
- **The continuation gate.** The gate's compact shadow now seals and
  releases in turn before each gated mutation, instead of only sealing. No
  gate step on the shadow needs its history or a segment (it restores the
  shadow from its continuation checkpoint and replays only the unsealed
  run), so it may release wherever it may seal. A released run differs from
  a sealed one only in its segment headers, archived evidence receipts, and
  continuation base, which nothing at boundary time reads; it writes the
  continuation checkpoint that a restore at that cut writes and settles
  alike afterwards. `a_released_run_continues_in_lockstep` compares sealed,
  released, alternating, and restored runs with an unsealed (gated) one.

Formats and hashes: no persisted format changes. The snapshot, commitment,
checkpoint and evidence-journal, paged-checkpoint, continuation checkpoint
(4), state revision, admission cursor, and replay revision formats, every
hash domain, and every plugin semantic hash are unchanged; `ContinuationBase`
is not persisted (a restore builds it). Only the engine version changes with
the workspace version.

Source-incompatible changes: `ContinuationBase::continuation_hash` is now
`Option<String>` (`Some` after a continuation restore, `None` after a
release), which breaks code that reads it as a `String` or builds the
struct; `continuation_base()` is also `Some` after a release, not only after
a restore.

Upgrading, for hosts and plugin authors:

- A host that saves only continuation checkpoints and seals only to free
  memory replaces `seal_evidence` (and the segment it then dropped) with
  `release_evidence` at the same points. Write any compact or paged
  checkpoint, or snapshot or replay journal from segments, before the first
  release.
- A host drains `outbox_entries()`, and any other read of retained evidence
  it needs, before it releases: a release keeps no segment to rebuild them
  from.
- A host that keeps segments keeps sealing; a release ends its segment
  chain.
- Code that reads `continuation_base().continuation_hash` reads it with
  `.as_deref()`; `None` means a release set the base. A release replaces a
  restore's base, so a host that checks a loaded run's identity does so
  right after the load, before its first release, for example with
  `run.continuation_base().is_none_or(|base| base.continuation_hash.as_deref() != Some(saved_hash.as_str()))`
  as the mismatch test; the verified restore has already compared the hash.
  Code that took `continuation_base().is_some()` to mean "restored from a
  continuation checkpoint" now also sees a released run.
- Plugin authors change nothing: what a boundary can read after a release is
  what it can read after a seal.

Known limits:

- A fork made before a release keeps what the release dropped, and memory
  shared with a live fork is freed only when the fork is dropped.
- A release still computes the continuation closure, the request tables, and
  the time index over the released records, as a seal does; only the
  segment copy and the archive index are skipped. Its cost was not
  measured.
- A released run cannot be exactly replayed or audited from segments; keep a
  full save from before the first release for that.
- Outbox delivery identities and retained-evidence reads of the released
  boundaries are gone for good; there is no segment to read them from.

**Run budget partitions in live buckets, and the host revises the run
budget (`canwu-resource`, with `canwu-production` and the economy and
force-supply reference integrations: downstream gap G-120).** The design is
`docs/proposals/resource-live-root-split.md`; this entry, the rustdoc of the
new items, and the `canwu-resource` README ("Run budget partitions",
"Revising the run budget") are the contract.

What changed:

- **Each partition is a live record.** A run budget partition
  (`CompletionCapacityPartitionV1`, one per authority and operation
  namespace, identified by the new `CompletionPartitionKeyV1`) persists with
  its admission epoch as one entry of a live bucket `resource:live:{n}`:
  key `ResourceLiveRecordKeyV1::Partition`, payload
  `ResourceLivePayloadV1::Partition(ResourceRunBudgetPartitionEntryV1)`. The
  live root keeps the budget's header (revision, totals, shared slots,
  digest), and `ResourceLiveLedgerV1` counts the partitions and admission
  epochs not attached and totals their reserved pending slots and
  guaranteed units. A lease admission (`Acquire`, `SingleStepLease`) reads
  and writes only its own partition, and an external participant grant
  reads only its own, so a lease writes the live root and one live bucket
  whatever the number of authorities; before 0.26.0 the live root held every
  partition and epoch, and its bytes grew with the number of authorities.
  The resource plugin attaches the partitions a packet names
  (`ResourceOperationRequestV1::partition_keys`, and the completion and
  revision packets) before it settles it; a boundary that would read a
  partition it attached neither as present nor as absent fails with
  `invalid_boundary` before it writes, in release builds too.
- **The canonical live bucket count doubles,** from 16,384 to 32,768, since
  the canonical limits now place up to 1,024 partitions in live buckets
  beside the accounts, grants, definitions, units, and custodian indexes.
- **Partial and whole states.** A whole state (`resource_state`,
  `ResourceRootReader::attach_all`, `from_records`) holds every partition in
  `run_budget.partitions` and every epoch in `completion_leases.epochs`, as
  before. A partial state holds only the attached ones there; the new
  `ResourceState::partition`, `holds_partition`, `admission_epoch`, and
  `partition_count` answer for the whole root and return an error for a
  partition that was never attached. In every state the epochs name only
  partitions the state holds.
- **The host revises the run budget.**
  `enqueue_resource_run_budget_revision` queues
  `ResourceOperationRequestV1::ReviseRunBudget(ResourceReviseRunBudgetRequestV1)`
  on the new host-only ingress `RESOURCE_RUN_BUDGET_REVISION_INGRESS`
  (`resource_run_budget_revision_v1`). It names the expected budget
  revision, the totals after the revision, the keys to retire (at most
  `MAX_RUN_BUDGET_REVISION_CHANGES`, 256, retired and added together), the
  partitions to add in ascending key order, and current evidence of an
  adapter evidence kind. It settles all or nothing: retired keys leave with
  their epochs, added partitions enter with none, the totals change, the
  budget revision advances by one, and the digest is recomputed; it leaves
  one `ReviseRunBudget` outcome (`ResourceOperationKind::ReviseRunBudget`)
  that keeps the evidence, with the number of keys as its quantity, and marks
  no report grant dirty. A key in use is not retired (`invalid_lifecycle`): an
  acquisition of that authority and namespace in the lease book, an external
  participant grant of it that is held, prepared, or consumed, or a
  completion report reservation of one of its acquisitions or participants.
  The other refusals: `version_conflict` (stale revision or evidence),
  `limit_exceeded` (too many keys, an added partition outside its V1 bounds,
  a total of 0, more than 1,024 shared slots, or after the change more than
  1,024 pending slots or partitions, guarantees above the total, or a total
  below the units the lease book or the external participant book holds,
  each on its own), `invalid_definition` (nothing to change, or `add` out of
  order), `not_found` (a retired key the budget lacks), and `idempotency_conflict`
  (an added key the budget holds and the request does not retire). A tracked
  command or adapter packet that carries the operation is refused
  (`InvalidAuthority`), and a packet another plugin schedules on the ingress
  settles nothing. `enqueue_resource_run_budget_revision` refuses
  (`InvalidPayload`) a request with more than 256 keys or an `add` out of
  key order before it is queued. Grants admitted under an earlier budget
  revision stay valid.
- **The budget digest covers the header only.** `RunBudgetRevisionV1`'s
  `semantic_digest` is now the BLAKE3 of the domain
  `canwu.resource.run-budget.v2` over the revision, the totals, and the
  shared slots, so a partial state checks it; partitions are checked one by
  one. `RunBudgetRevisionV1::validate` now requires the partitions in
  strictly ascending key order (`seal` and `install_run_budget` sort them)
  and an operation namespace of at most
  `MAX_COMPLETION_OPERATION_NAMESPACE_BYTES` (160) bytes; a budget holds at
  most `MAX_RUN_BUDGET_PARTITIONS` (1,024) partitions.
- **`install_run_budget`** refuses a partial state, and drops the epochs of
  partitions the new budget does not hold.
- **Live root decoding.** `decode_live_root` and `into_record` refuse a root
  that holds partitions or epochs inline; `into_records` places them in
  their buckets.
- **Production archives across a revision.** The production archive no
  longer requires a resource participant grant's run budget revision to
  equal production's own grant's: a project completed after a revision
  archives. Production's own run budget (`production_run_budget`) now
  validates under the 0.26.0 rules too: the header-only digest, partitions
  in ascending key order, and the 160-byte namespace bound. Its semantic
  hash line names the archive rule only; the hash covers both.

Formats and hashes that change:

| Item | 0.25.0 | 0.26.0 | What changed |
| --- | --- | --- | --- |
| `RESOURCE_STATE_FORMAT_VERSION` | 7 | 8 | the live root holds the run budget header only; partitions and epochs are counted in its live ledger; the new operation and outcome kind `ReviseRunBudget` |
| `RESOURCE_LIVE_BUCKET_FORMAT_VERSION` | 2 | 3 | the new entry kind `Partition` (`ResourceRunBudgetPartitionEntryV1`); the ledger's four new counts |
| `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION` | 2 | 2 | unchanged |
| Run budget digest domain | `canwu.resource.run-budget.v1` (header and every partition) | `canwu.resource.run-budget.v2` (header only) | a partial state checks the digest |
| Canonical live bucket count | 16,384 | 32,768 | room for 1,024 partitions |
| `RESOURCE_SEMANTIC_HASH` | `a5286b07…c018` | `94e4ce5a…ebb2` | BLAKE3 of `canwu-resource plugin semantic hash 0.26.0: run budget partitions in live buckets, host run budget revision`; the descriptor gains the ingress `resource_run_budget_revision_v1` |
| `PRODUCTION_SEMANTIC_HASH` | `c9cdf797…7afc` | `2d49d7b5…30d0` | BLAKE3 of `canwu-production 0.26.0 semantics: a resource participant grant may be of an earlier run budget revision than production's own grant`; the hash also covers production's own run budget validating under the 0.26.0 rules (header digest, key order, namespace bound) |
| `canwu-economy-reference` semantic hash | `acba44da…0c7b` | `03636779…420a` | BLAKE3 of `canwu-economy-reference 0.26.0 semantics: run budget partitions in ascending key order, run budget digest of its header` |
| `canwu-force-supply-reference` semantic hash | `41e410db…f18e` | `2130b3d4…6548` | BLAKE3 of `canwu-force-supply-reference 0.26.0 semantics: run budget partitions in ascending key order, run budget digest of its header` |

Every checkpoint hash of a run that registers the resource plugin changes.
The source-incompatible changes are the new variants
`ResourceOperationRequestV1::ReviseRunBudget`,
`ResourceOperationKind::ReviseRunBudget`,
`ResourceLiveRecordKeyV1::Partition`, and `ResourceLivePayloadV1::Partition`,
which break an exhaustive match; the new public fields of
`ResourceLiveLedgerV1` (`partitions`, `admission_epochs`,
`partition_reserved_pending_slots`, `partition_guaranteed_units`), which
break a struct literal; a crate-private field of `ResourceState` (the
partition probes a partial state keeps), so a `ResourceState` can no longer
be built with a struct literal or destructured exhaustively outside
`canwu-resource`; and, in behaviour, that a partial reader no longer
sees every partition and epoch in `run_budget.partitions` and
`completion_leases.epochs`, that a budget whose partitions are out of key
order no longer validates unsealed, and that a live root with partitions
inline no longer decodes.

Upgrading from 0.25.0, for hosts and plugin authors:

- **Pin `=0.26.0`** for `canwu-api` and every extension. There is no
  migration: nothing written by 0.25.0 loads.
- **Matches and literals.** Add arms for the new variants, and the four new
  counts to `ResourceLiveLedgerV1` literals (or build them with `default()`
  and the persistence helpers). Build a `ResourceState` with
  `ResourceState::empty` and the `install_*` methods, `from_records`, or a
  reader, not a struct literal.
- **Detached operations.** `ResourceState::apply_operation` on a partial
  state reads a partition it did not attach as absent, so a lease of its
  authority is refused `invalid_authority`; apply operations to a whole
  state, or attach every partition the operation names first.
- **Reading partitions.** A reader of a partial root (`resource_root_in_view`,
  `ResourceRootReader` with named records) that read
  `run_budget.partitions` or `completion_leases.epochs` reads
  `ResourceState::partition`, `holds_partition`, `admission_epoch`, or
  `partition_count` instead, and attaches the partitions it needs with
  `attach_live([ResourceLiveRecordKeyV1::Partition(key)])`. A whole-root
  reader needs no change.
- **Authored budgets.** Build a budget with `RunBudgetRevisionV1::seal` or
  install it with `install_run_budget`, which sort the partitions; keep each
  operation namespace within 160 bytes. Install the budget before
  `into_records`, as before; `into_record` refuses a root with partitions.
- **Revising.** Revise a running root's budget only through
  `enqueue_resource_run_budget_revision`, citing a record kind passed to
  `ResourcePlugin::new`. A retirement refused `invalid_lifecycle` succeeds
  once the authority's lease or participant has finished and its report
  has published: send it again then. Send additions in a revision of their
  own when one busy key should not hold them back. Lowering
  `total_completion_units` can make the later grant of an acquisition that
  is requested but not yet granted fail `limit_exceeded`. Order the revision after the coordinating plugin
  has finished an authority's work: a coordinator's own acquisition holds
  nothing in the resource book until it asks for its resource participant,
  so a revision can retire the partition beneath it, and that participant
  request is then refused (`invalid_authority`), as is an `Acquire` queued
  before the revision that settles after it.
- **A re-added key starts afresh.** A key retired and added again gets a
  fresh admission epoch, so its token bucket refills and its backward-time
  guard restarts.
- **Saves.** Write fresh saves with 0.26.0.

Known limits carried by this change:

- External participant grants that end without completing (released,
  expired, or rejected) are never pruned: they stay in the live root for the
  run and count against the 1,024-grant bound, so a long run eventually
  refuses new external participants. They no longer hold their partition in
  use. This predates 0.26.0 and is not fixed here.
- The rest of the live root (open demands, transfers, leases in flight,
  report grants, observation heads, external participants) is still decoded
  whole and copied per operation; it no longer grows with the number of
  partitions.
- A budget holds at most 1,024 partitions, as before; a host with more
  authorities shares partitions among them or revises the budget as
  authorities come and go.
- Partition and epoch persistence is one entry per key: a key's partition
  and epoch are written together whenever either changes.
- The canonical live bucket count doubles for every root at canonical
  limits, with or without partitions: the 1,024 partitions are under 2 % of
  the canonical live record budget, but adding them crosses the power of
  two. Live buckets are about half as full on average, so a root with many
  accounts stores somewhat more bucket records, and a pooled demand's
  allocation pass, which reads every account, lists and reads more
  buckets.

Version 0.25.0 is a pre-1.0 minor release. Its change comes from one
package: settled fiscal executions leave the hot book (`canwu-fiscal`, with
the `canwu-ming-fiscal-reference` adapter: downstream gap G-118). It has no
proposal of its own: this entry, the rustdoc of the new items, and the
`canwu-fiscal` README ("Records and byte budgets", "Accounting cycles and
the archive") are the contract.

What changed:

- **A settled request moves out of its book.** The receipt that brings an
  execution request's fulfilled quantity (its `Fulfilled` and `Partial`
  receipts) to its own quantity moves the request, with all of its receipts,
  out of its `FiscalCycleBook` into its scope's settled bucket: a new record
  kind, `canwu.fiscal:settled` (`FiscalSettledRecord`, payload
  `FiscalSettledBucket`), with identity `{scope}/{n}`, where `n` is the
  first two hex digits of the `canwu.fiscal.settled-bucket.v1` digest of the
  request ID modulo `FISCAL_SETTLED_BUCKETS` (8). The book keeps, per
  assessment, the figures of what moved out (`FiscalCycleBook::settled`, a
  map of `FiscalSettledFigures`: request and receipt counts, the requested
  collection, and the fulfilled quantity by kind), which its totals, the
  per-book caps, and the reports read. A ledger write therefore costs the
  scope's open requests, not its settled history. A later `Rejected` or
  `Excused` receipt of a settled request joins it in its bucket and counts
  in its book's figures; a receipt past its quantity is refused as before.
- **The rules are unchanged.** Receipt IDs, evidence versions, and external
  operations are unique among the scope's hot and settled receipts, and
  request IDs among its hot and settled requests, while the book is hot: a
  scope that has settled requests has all of its buckets loaded once per
  boundary for its receipts and audits. A resend of a settled receipt
  changes nothing, an `AuthorizeExecution` that reuses a settled request's
  ID is rejected (`fiscal execution request identity already exists`), and
  an audit finding may name a settled request or receipt. Totals, report
  facts, closing, and every receipt refusal read as when the request was
  hot.
- **The archive takes the whole book.** An archive commit merges a book's
  settled requests and their receipts back into the archived book
  (`FiscalCycleBook::merged`), so the archive blob format
  (`FISCAL_ARCHIVE_BLOB_FORMAT_VERSION` 1) and an archived book's content do
  not change, and the commit empties those entries from the buckets. An
  emptied bucket stays as an empty record. Moving a request out archives
  nothing and raises no ledger or office watermark; only an archive commit
  does, as before. `prepare_fiscal_archive` also reads the buckets of a
  scope one of whose closed books has settled requests, and the citations
  check before a seal covers the settled receipts.
- **A bucket's budget.** A settled bucket declares the evidence versions its
  receipts cite as payload-required evidence, as a ledger does, and is held
  to `MAX_FISCAL_LEDGER_RECORD_BYTES` less `FISCAL_RECORD_RING_RESERVE_BYTES`
  at settlement; a receipt that would put its bucket past that is refused
  with `state_budget_exhausted` (`the receipt would put its settled bucket
  past its byte budget`). Activation holds every bucket to that budget as it
  does a ledger.
- **New public items.** `FISCAL_SETTLED_BUCKETS`, `FiscalSettledRecord`,
  `FiscalSettledBucket`, `FiscalSettledExecution`, `FiscalSettledFigures`,
  `FiscalRecordKind::Settled`, `fiscal_settled_reference(scope, request_id)`,
  `FiscalState::settled` (the buckets by record identity),
  `FiscalState::settled_executions`, `FiscalState::settled_execution`,
  `FiscalState::execution_request` (hot or settled, with its book),
  `FiscalCycleBook::settled`, `request_count`, `receipt_count`, and
  `merged` (the whole book; it matches entries by cycle only, so pass only
  the book's scope's entries, and it refuses entries that do not add up to
  the book's settled figures), `FiscalSettledBucket::new`, and
  `FiscalSettledExecution::fulfilled`. `FiscalState::execution_requests` and
  `execution_receipts` now list the settled ones after the hot ones.
- **Audit targets.** An audit's target resolves by kind in the order 0.24.0
  used, settled objects included: an assessment, then an execution request
  (in its book, then settled), then a receipt (in its book, then settled), so
  an ID that two kinds share names the object it named when everything was
  hot.
- **Archive refusal.** An archive whose loaded settled entries of a book do
  not add up to the book's settled figures is refused
  (`FiscalArchiveError::Mismatch` at preparation, a refused commit at
  settlement) rather than archive the book without them.
- **Reference adapter.** `canwu-ming-fiscal-reference` reads a request that
  settled from its bucket when it records an execution result, so it
  declares a read of `canwu.fiscal:settled`, and
  `validate_ming_fiscal_reference` checks settled receipts too.

Formats and hashes that change:

| Item | 0.24.0 | 0.25.0 | What changed |
| --- | --- | --- | --- |
| `FISCAL_RUNTIME_SCHEMA_VERSION` | 6 | 7 | the new record kind `settled`; `FiscalCycleBook::settled`, written only when non-empty; a fulfilled request is never in its book |
| `canwu-fiscal` plugin identity | `0.6.0-experimental`, semantic hash `8b370085…9afe` | `0.7.0-experimental`, semantic hash `c0ec6a49…1475` | BLAKE3 of `canwu-fiscal plugin semantic hash 0.7.0-experimental: settled executions leave the hot book`; the settle and report systems write, and every fiscal command and system reads, the new kind |
| `canwu.ming-fiscal-reference` plugin identity | `1`, semantic hash `67cba604…0862` | `2`, semantic hash `e5bde20a…2855` | BLAKE3 of `canwu.ming-fiscal-reference plugin semantic hash 2: settled executions are read from their bucket`; its system reads the new kind |
| Fiscal archive blob format | 1 | 1 | unchanged: an archived book is the whole book |

Every checkpoint hash of a run that registers the fiscal plugin changes,
and a ledger with settled requests has different bytes and hashes. The
source-incompatible changes are the new public fields `FiscalState::settled`
and `FiscalCycleBook::settled`, which break a struct literal outside the
workspace, the new variant `FiscalRecordKind::Settled`, which breaks an
exhaustive match (`FiscalRecordKind::ALL` has 11 kinds), and
`FiscalState::recompute_derived`, which now returns
`Result<(), CanwuError>`.

Upgrading from 0.24.0, for hosts and plugin authors:

- **Pin `=0.25.0`** for `canwu-api` and every extension. There is no
  migration: nothing written by 0.24.0 loads, and a 0.24.0 run would be
  refused by the fiscal plugin's semantic hash too.
- **Struct literals and matches.** Add `settled: BTreeMap::new()` to
  `FiscalState` and `FiscalCycleBook` literals (or build books with
  `FiscalCycleBook::open`), and a `Settled` arm to exhaustive matches on
  `FiscalRecordKind`.
- **Finding a request.** `FiscalScopeLedger::book_of_request` and a book's
  `execution_requests` and `execution_receipts` hold only open requests now.
  Use `FiscalState::execution_request(scope, request_id)` to find one hot or
  settled, `settled_execution` for a settled one, and `execution_requests` /
  `execution_receipts` to list them all. Book totals and report facts need
  no change.
- **A plugin that reads requests from records.** Read the ledger first; if
  the request is not hot, read the bucket record
  `fiscal_settled_reference(scope, request_id)` and its entry, and declare a
  read of `StateKey::new(FiscalSettledRecord::NAMESPACE,
  FiscalSettledRecord::NAME)`, as the reference adapter does.
- **Authored states.** `FiscalState::into_records` moves an authored
  request whose receipts fulfil it into its bucket, so author receipts with
  the `add_*` helpers as before. A record set that keeps a fulfilled request
  in its book, or whose book figures differ from its buckets, is refused.
  `FiscalState::recompute_derived` (which `into_records` runs) now moves
  requests between records as well as recomputing derived fields, and
  returns the reason a fulfilled request cannot move: its ID is already
  settled in its scope (one request ID authored in two books), or its
  figures overflow; handle its `Result`. `FiscalState::validate` and
  `FiscalScopeLedger::validate` refuse a state that holds a request fulfilled
  to its quantity in its book, so validate after `recompute_derived` or
  `into_records`, not before. `FiscalState::add_execution_receipt` adds only
  to a request still in its book: on a state read with `load_fiscal_state`, a
  settled request takes no authored receipt (send one through
  `enqueue_execution_receipts`).
- **Saves.** Write fresh saves and start new fiscal archives with 0.25.0.

Known limits carried by this release:

- The bucket a receipt writes holds every settled request of its bucket not
  yet archived, about `1 / FISCAL_SETTLED_BUCKETS` of the scope's settled
  history, so its write still grows with that history between archives,
  eight times slower than the ledger did; close and archive books as
  before. The number of buckets is fixed for a run (a constant, so changing
  it is a new plugin version) and trades records against write size: each
  bucket is a record whose sealed receipt is kept for good.
- A scope with settled requests has all eight of its buckets read and
  decoded at the first receipt, or the first audit of a target that is
  neither a hot assessment nor a hot request, of a boundary; the buckets an
  audit reads are copied for that action.
- Each receipt of such a scope scans the scope's settled entries: it finds
  its request among them and rebuilds the sets of consumed evidence and
  operations over the scope's hot and settled receipts, once per receipt.
  That is O(receipts in the packet times receipts of the scope not yet
  archived), as before, but the receipts scanned now include the settled
  history held in the buckets, up to about nine times what one ledger held.
- An archived book is the whole book, so it is no longer bounded by one
  ledger record: at worst the ledger's 256 KiB plus its share of eight
  buckets of up to 252 KiB each, about 2.25 MiB. Archive blobs are limited
  by record count (`MAX_FISCAL_ARCHIVE_RECORDS_PER_BLOB`, 64), so a
  worst-case blob grows about nine times (from about 16 MiB to about
  144 MiB), and `apply_fiscal_archive_commit` rebuilds those pages inside
  the boundary. Archive books in smaller commits when they are large.
- An emptied bucket is never retired, so a scope keeps up to eight bucket
  records once it has settled requests.
- Only full fulfilment moves a request out: a request whose receipts are
  `Rejected` or `Excused` and never fulfilled stays hot until its book is
  archived.

Version 0.24.0 is a pre-1.0 minor release. Its changes come from four
packages. None has a proposal of its own: this entry, the rustdoc of the new
items, and the crate READMEs are the contract.

- Custody-addressed tickets (`canwu-decision`, `canwu-sim`, `canwu-api`:
  downstream gap G-98).
- Account capacity change (`canwu-resource`: downstream gap G-111).
- Facility condition falls, repairs of degraded and damaged facilities, and
  expansion projects (`canwu-production`: downstream gaps G-99 and G-110).
- Engagement groups, siege surrender, and order confusion charged by the day
  (`canwu-military`; the design text is updated in the
  [military engagements proposal](proposals/military-engagements.md):
  downstream gaps G-100 to G-102).

What changed, in one list:

- **A ticket a person in custody decides.** A host may put a question to a
  `Captive` or `Detained` person as a decision ticket: it sets
  `DecisionTicketDraft::custody_addressed` to
  `Some(DecisionCustodyAddress::new(custodian))` at `DecisionMutation::Open`.
  The mark is kept for the ticket's life (`DecisionTicket::custody_addressed`)
  and is part of the committed ticket, so of the state hash. Such an `Open`
  is admitted only while the decision maker is a person, alive, and `Captive`
  or `Detained` by exactly that custodian
  (`PersonAvailability::is_held_by(&custodian)`): a dead or missing decision
  maker is refused with `DecisionMakerUnavailable`, one who is free or held
  by another with `InvalidDecision`. While that custody holds, the mark
  exempts the ticket from every availability gate: the decision-maker check
  at `Open` and at preparation (`prepare_decision`, `drive_decision`,
  `ResolveDecisionRandomly`), the controller-authority check at `Open`,
  `Reassign`, `Resolve`, and preparation where the authority person is the
  decision maker, and both passes of the end-of-boundary sweep. So the
  captive's own controller answers it. An ordinary ticket for the same
  person keeps every earlier rule: it is refused with
  `DecisionMakerUnavailable` and, if open, cancelled with
  `decision_maker_unavailable`.
- **How custody ends a ticket.** A person availability change that ends the
  custody a ticket is addressed in cancels the ticket at the end of the same
  boundary, also when the change makes the person available. The reason
  follows the new availability: `decision_maker_dead`
  (`DECISION_MAKER_DEAD_REASON`) when the person dies, `custody_ended`
  (`CUSTODY_ENDED_REASON`) when the person is available again, and
  `custody_transferred` (`CUSTODY_TRANSFERRED_REASON`) when the person is
  still `Captive` or `Detained` but held by another custodian, or by none.
  The cancelled IDs are in the change's new
  `BoundaryPersonAvailabilityChange::cancelled_custody_tickets`, in ticket-ID
  order. A person who goes `Missing` has their custody-addressed tickets
  cancelled with `decision_maker_unavailable`, listed in `cancelled_tickets`.
  A custody-addressed ticket whose controller acts for another person who
  becomes unavailable is cancelled with `controller_authority_unavailable`,
  listed in that person's `cancelled_controller_tickets`, as an ordinary
  ticket is. A transfer has no event of its own: it is any change whose new
  custodian differs from the ticket's, and a question to the captive then
  needs a new ticket that names the new custodian.
- **No command options on a custody-addressed ticket.** Command admission
  still refuses a captive issuer (`IssuerUnavailable`), so a command the
  captive's answer carried could never be issued. `Open` and `ReplaceOptions`
  refuse a `DecisionAction::Command` option on such a ticket with
  `InvalidDecision`; the host reads the selected option and applies the
  answer itself.
- **A host can change an open account's capacity.**
  `ResourceOperationRequestV1::SetAccountCapacity(ResourceSetAccountCapacityRequestV1 { operation_key, account, expected_account_revision, capacity_after, evidence })`
  sets `ResourceAccount::capacity` to `capacity_after` (`None` removes the
  bound) and advances the account revision. Only the host application sends
  it, through `enqueue_resource_account_capacity(canwu, due_at, &request)`
  on the new internal ingress `resource_account_capacity_v1`
  (`RESOURCE_ACCOUNT_CAPACITY_INGRESS`); a tracked command that carries it
  is rejected at admission with `InvalidAuthority`,
  `resource_adapter_ingress` refuses it with `InvalidAuthority`, an adapter
  packet that carries it is skipped with `failed_settlement_checks`, and a
  packet another plugin schedules on the capacity ingress settles nothing
  and leaves a `failed_settlement_checks` skip event. Like a rescope, it
  needs no completion lease and leaves one outcome, of the new kind
  `ResourceOperationKind::SetAccountCapacity`, that keeps `evidence` as its
  one exact evidence item. The evidence is the record of whatever changed
  the store, such as a completed works record: it must be its record's
  current version when the host queues the request and again when it
  settles, and of one of the adapter evidence kinds given to
  `ResourcePlugin::new`.
- **The capacity rule.** A capacity that is not lower than the current one
  (a rise, or the same figure) must hold the account's balance; reserved
  stock and the stock a protected floor keeps are part of the balance. A
  lowering, which is a capacity below the current one or any capacity on an
  account that had none, must also leave room for the escrow of every open
  transfer that names the account as its source or destination, so stock in
  flight that an acceptance or a return could still credit keeps its room.
  This is stricter than the downstream gap row, which asked only for
  `capacity_after` at or above the balance. A closed account is refused,
  where a rescope accepts one. Reservations, demands, access grants, and the
  protected floor carry over unchanged.
- **Facility condition falls.**
  `ProductionOperation::RecordFacilityCondition { facility, expected_generation, condition_after_per_mille, lifecycle_after, cause, evidence }`
  records that a standing facility's condition fell because of wear, a
  hazard, or a hostile act
  (`FacilityConditionCause::{Wear, Hazard, Hostile}`). It is
  admitted for the site's holder, on the named generation, while the
  facility is `Operational`, `Degraded`, or `Damaged`, and only when
  `condition_after_per_mille` is at most the current condition: a rise stays
  a project's. `lifecycle_after` follows the engine's damage line,
  `FACILITY_DAMAGED_CONDITION_PER_MILLE` (250): `Damaged` at or below it;
  above it `Degraded`, or `Operational` for a facility that still is. A
  record that changes neither the condition nor the lifecycle is refused.
  The generation does not change, and a facility whose condition reaches 0
  leaves incident evaluation.
- **Evidence of a condition fall.** The holder, generation, and fall rules
  run first, so a rejection does not reveal whether a record exists. Then
  `evidence.version` must be the current exact version of its record when
  the operation settles (the record may be of any kind), and
  `evidence.semantic_digest` must be the
  `canwu.production.provider-evidence.v1` hash of that record
  (`canwu_api::canonical_hash`), where the hashed value is the whole
  `canwu_api::DomainRecord` at the cited version, not its payload. Neither
  `evidence.capability` nor `evidence.semantic_digest` may be empty or only
  whitespace; that is checked with the first rules. The binding's `kind`
  and `available_quantity` are not checked for condition evidence. The
  outcome keeps the binding.
- **Repairs start from a degraded or damaged facility.** A
  `FacilityProjectKind::Repair` project is admitted on a `Degraded` or
  `Damaged` facility as well as a `Repairing` one, and completes if the
  facility is in any of the three when the work ends. A worn facility that is
  still `Operational` above the line first records `Degraded` with
  `RecordFacilityCondition`.
- **Expansion projects.** `FacilityProjectKind::Expand { capacity_after }`
  raises an `Operational` facility's capacity. `capacity_after` lists every
  capability of the completed facility: each capability the facility has is
  kept at no less than its current figure, so none is dropped or lowered;
  every figure is positive; every name is non-empty, has no leading or
  trailing whitespace, and is at most `MAX_PRODUCTION_IDENTIFIER_BYTES`
  (160) long; there are at most `MAX_FACILITY_CAPACITY_ENTRIES` (64)
  entries; and the capacity differs from the current one
  (`is_facility_capacity_expansion`). The completed facility has exactly
  that capacity and, like every completed project, is `Operational` at
  1,000 ‰ in the next generation, also when the facility fell, was damaged,
  or stopped for repair while the work ran. A `Construction` project on an
  `Operational` facility is still refused.
- **Engagement groups.**
  `MilitaryCommandV1::OpenGroupEngagements(Box<OpenGroupEngagementsV1>)`
  opens one engagement per command group of one side at one site, each
  against the same forces of the other side. Each `CommandGroupV1` names its
  engagement `id`, its `forces`, its report `holders`, and its own condition
  `input`; the command names the `shared` forces with their holders and
  input. Each group's engagement is admitted as an `OpenEngagement` would
  be, and all are admitted before any opens; every command group belongs to
  one owner, every force is named once, and a command group whose opening
  share of the shared men would be 0 is refused. The engagements carry
  `EngagementStateV1::group`, an `EngagementGroupV1 { shared, engagements,
  shared_opened_men }`. At every step the shared forces' present men are
  split over the group's engagements still fighting, in proportion to each
  command group's present men, by largest remainder; an engagement whose
  share is 0 while the shared forces still have men skips that step. The
  group's engagements step interleaved in time order on one step grid, and
  the shared side's cohesion, battle shock, and order-confusion state
  (`confusion_carry` and `confusion_paid_to`) are one figure that each step
  moves and copies to every open engagement of the group. The shared
  forces' losses and cohesion are therefore counted once, and no span of
  their order confusion is charged twice, across engagements or across
  boundaries. The gap's case holds: two groups against one enemy force
  resolve as two engagements on the same day.
- **Orders on a shared side reach the whole group.** A `SupplyInput`
  condition or an `OrderAction` for an engagement group's shared side
  applies to every open engagement of the group and advances each one's
  `host_revision`. A `ReviseStepProfile` on one engagement, from either
  side's controller, revises every open engagement of the group and resumes
  the held ones, so the group keeps one step grid: a resumed engagement
  snaps to the latest grid point at or before now. A shared-side
  `SupplyInput` condition resumes the held ones in the same way. An order or
  input for a command group's own side changes that engagement only.
- **Siege surrender.**
  `MilitaryCommandV1::SurrenderSiege { siege, expected_host_revision }`, from
  a trusted issuer or a controller of a defender, ends the siege `Fell` with
  the new end cause `SiegeEndCause::Surrendered`. An assault in progress
  closes `AttackerPrevailed`, a sortie in progress `Abandoned`, both with
  `site_fell`. The defenders are not dispersed: each leaves the siege and
  the fight with its men, free at the site for the host to take.
- **Order confusion costs by the day.** `CohesionRuleV1::confusion` is
  replaced by `confusion_per_day`: the cohesion one source of order
  confusion costs a side over one rulebook day of fighting
  (`siege.day_minutes`). The plugin charges it after the resolver, by the
  time fought: each side keeps the time its confusion is paid up to
  (`SideStateV1::confusion_paid_to`, the opening time at first), and a step
  at `at` owes `confusion_carry + order_confusion × confusion_per_day × (at −
  confusion_paid_to)` cohesion-minutes, pays `owed / siege.day_minutes`
  whole points, carries `owed % siege.day_minutes` in
  `SideStateV1::confusion_carry`, and moves the paid-up-to time to `at`.
  For a lone engagement that span is the step
  length, so one source costs exactly `confusion_per_day` a day at a
  half-hour profile and at a day profile alike. `ParametricStepResolver` no
  longer reads `order_confusion`; its cohesion loss is
  `floor((rate × per_inflicted + base) × step_scale_bp / 10^4)`, with `rate`
  the unscaled per-step rate of the proposal's §8.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.24.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.24.0"` and the
same version of every extension. Nothing written by 0.23.0 is read by
0.24.0. There is no migration and no decoding of an old shape: the exact
engine-version check refuses every 0.23.0 snapshot, checkpoint journal, paged
checkpoint, continuation checkpoint, replay journal, evidence segment, and
scenario that records its engine version; a commitment at format 8, a
decision archive blob or receipt at format 2, a resource root at state
format 6, a production archive blob at format 3, and a military payload at
schema version 2 are refused by their format as well; and a run that
registers the resource, production, or military plugin would also be refused
by that plugin's semantic hash. Retain the 0.23.0 engine to read 0.23.0
data.

Formats and hashes that change, each deliberately versioned:

| Item | 0.23.0 | 0.24.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation-checkpoint formats; state revision, admission cursor, and exact replay formats | 9, 8, 6, 7, 4; 3, 3, 3 | 9, 9, 6, 7, 4; 3, 3, 3 | commitment 9 commits to decision state through `canwu.commitment.decisions.v5`; the others keep their numbers because their own layout is unchanged (see below the table); the engine version in every checkpoint hash changes, as with any version change |
| Decision commitment | `canwu.commitment.decisions.v4` | `canwu.commitment.decisions.v5` | the same inputs (the controllers, the hot-history root, the archive receipt root, the admission batch); the new tag marks that a committed ticket may carry a custody address, so the decision root, the commitment roots, and the hashes over them change, also for a run with no marked ticket; a format 8 commitment is refused by its format as well as its engine version |
| `DecisionTicketDraft` and `DecisionTicket` (decision ingress, replay journal, snapshot and checkpoint decision state, continuation checkpoint, hot history, archive blobs) | — | `custody_addressed: Option<DecisionCustodyAddress>` | omitted when `None`, so an ordinary ticket serializes as before; load refuses a marked ticket whose decision maker is not a person, whose custodian is the decision maker or is not an entity of the run, or that carries a command option |
| `DECISION_ARCHIVE_FORMAT_VERSION` (archive blob, receipt, verified archive commit) | 2 | 3 | an archived ticket may carry its custody address; a blob records no engine version, so its format alone names its shape, and a format 2 blob or receipt is refused |
| `BoundaryPersonAvailabilityChange::cancelled_custody_tickets` (in `BoundaryRecord::person_availability_changes`) | — | new field, omitted while empty | a member of the boundary hash material (`canwu.boundary-record.v1`), so of the boundary chain; snapshot validation recomputes it with the other two cancellation lists |
| `RESOURCE_STATE_FORMAT_VERSION` (the resource root) | 6 | 7 | an outcome may be of kind `SetAccountCapacity`, and an account's capacity may change after it is created; the archive blob format (1) and both bucket formats (2) are unchanged, as for `RescopeAccount` in 0.19.0 |
| `RESOURCE_SEMANTIC_HASH` | `6fbe0308…159a` | `a5286b07…c018` | BLAKE3 of the line recorded in the constant's rustdoc; the descriptor also gains the internal ingress `resource_account_capacity_v1` |
| `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` | 3 | 4 | an archived project may be of kind `Expand` and an archived outcome a `RecordFacilityCondition`; a blob of any other format is refused; an archived `Expand` project's resulting asset must have exactly `capacity_after` |
| `PRODUCTION_SEMANTIC_HASH` | `eded5044…6d9e` | `c9cdf797…7afc` | BLAKE3 of the line recorded in the constant's rustdoc; the runtime record's encoding gains the new project kind and operation, and no format number of the root changes |
| `canwu-military` payloads (`SCHEMA_VERSION`) | 2 | 3 | the engagement record gains `group`, each side `confusion_carry` and `confusion_paid_to`, the rulebook's cohesion rule `confusion_per_day` in place of `confusion`, and a siege may end `Surrendered`; the plugin keeps one schema version for all its payloads, so no 0.23.0 military record or rulebook loads |
| `MilitaryCommandV1` (the `military_command_v1` and `military_apply_v1` payloads in the journals) | 18 variants | 20 variants | adds `OpenGroupEngagements` and `SurrenderSiege` |
| `canwu-military` plugin descriptor | version `0.21.0` | version `0.24.0` | the plugin version is part of its semantic hash, so the hash changes; the `engagement_report` and `engagement_outcome` knowledge schemas are unchanged |

Why the snapshot, checkpoint/evidence-journal, paged-checkpoint, and
continuation-checkpoint formats stay: the custody mark is an optional field
of the ticket those files already carry, and `cancelled_custody_tickets` an
optional field of a boundary record they already carry. Both are written only
when set, so a run with no custody-addressed ticket writes each of them in
the same layout as before (only the engine version, the commitment format,
and the commitment roots and hashes change), and none of their own fields,
envelopes, or page layouts changes. The commitment format moves because
its decision root tags
what a committed ticket may carry, exactly as it did for option biases in
0.21.0, and the decision archive format moves because an archive blob records
no engine version. The state-revision, admission-cursor, and exact-replay
formats do not describe tickets and are untouched. A 0.23.0 file of any of
these kinds is still refused, by the exact engine-version check.

Semantic identities that differ from 0.23.0: `canwu-resource`,
`canwu-production`, and `canwu-military`. The other first-party plugins keep
their semantic hash constants; every `GuardedUtilityPolicy` hash is
unchanged, since the custody mark is ticket content. As with any version
change, first-party plugins that take their plugin version from the crate
version report a new one.

New and changed public contracts, by crate:

- `canwu-decision`: `DecisionCustodyAddress { custodian: EntityRef }` (new,
  with `new`); `DecisionTicketDraft::custody_addressed` and
  `DecisionTicket::custody_addressed` (new fields);
  `DECISION_ARCHIVE_FORMAT_VERSION` is 3. `Open` and `ReplaceOptions` refuse,
  as recorded decision attempts with `InvalidDecision`, a mark on a ticket
  whose decision maker is not a person, a custodian equal to the decision
  maker, and a `DecisionAction::Command` option on a marked ticket. The
  availability check runs first, so a marked `Open` whose decision maker is
  dead or missing is `DecisionMakerUnavailable` even when the custodian
  equals the decision maker. The mark is set only at `Open`; no mutation
  adds or removes it.
- `canwu-sim`, re-exported by `canwu-api`: `DecisionCustodyAddress`;
  `PersonAvailability::is_held_by(&EntityRef)` (new: alive and `Captive` or
  `Detained` by exactly that custodian); `CUSTODY_ENDED_REASON`,
  `DECISION_MAKER_DEAD_REASON`, and `CUSTODY_TRANSFERRED_REASON` (new);
  `BoundaryPersonAvailabilityChange::cancelled_custody_tickets` (new field);
  `COMMITMENT_FORMAT_VERSION` is 9. A custody-addressed `Open` whose
  decision maker is not held by the ticket's custodian is a recorded
  rejection (`DecisionMakerUnavailable` when that person is dead or missing,
  `InvalidDecision` when free or held by another); preparation of such
  a ticket once its custody no longer holds returns
  `DecisionMakerUnavailable`. No error code is new.
- `canwu-api`: re-exports only; no method is added to `Canwu`,
  `CompactedCanwu`, or `CanwuRun`.
- `canwu-resource`: `ResourceSetAccountCapacityRequestV1`,
  `ResourceOperationRequestV1::SetAccountCapacity`,
  `ResourceOperationKind::SetAccountCapacity`,
  `enqueue_resource_account_capacity`, and
  `RESOURCE_ACCOUNT_CAPACITY_INGRESS` (new); `RESOURCE_STATE_FORMAT_VERSION`
  is 7. The enqueue call refuses a reserved operation key and evidence that
  is not its record's current version (`EvidenceUnavailable`), queuing
  nothing. At settlement each refusal is the operation's recorded rejection:
  `not_found` (no such account), `version_conflict` (a stale account
  revision, or evidence no longer current), `invalid_lifecycle` (a closed
  account, or a completion lease, local or an external participant's, that
  locks the account's current revision), `capacity_exceeded` (the rule
  above), and `invalid_authority` (evidence that is not of an adapter
  evidence kind). A result that does not fit the root is skipped with a
  `RESOURCE_INGRESS_SKIPPED_EVENT`, as for any resource packet.
  `ResourceState::apply_operation` on a detached root has no simulation view
  and does not read the evidence; the plugin does.
- `canwu-production`: `ProductionOperation::RecordFacilityCondition`,
  `FacilityConditionCause`, `FACILITY_DAMAGED_CONDITION_PER_MILLE`,
  `FacilityProjectKind::Expand`, `is_facility_capacity_expansion`, and
  `MAX_FACILITY_CAPACITY_ENTRIES` (new); `FacilityProjectKind` is no longer
  `Copy`; `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` is 4. Every refusal is the
  operation's recorded rejection: a caller who does not hold the site or
  names another generation (`invalid_authority`); a rise, a lifecycle off the
  damage line, a facility that is not standing, a record that changes
  nothing, a capability or digest that is empty or only whitespace, or a
  digest that differs from the record's hash (`invalid_domain_record`);
  evidence that is not its record's
  current version (`domain_record_not_found`); an `Expand` on a facility that
  is not `Operational` or whose `capacity_after` is not an expansion
  (`invalid_domain_record`). State validation refuses a completed project
  whose result does not have its kind's capacity, and an open `Expand` that
  is no longer an expansion over the generation it started from.
- `canwu-military`: `MilitaryCommandV1::OpenGroupEngagements` and
  `MilitaryCommandV1::SurrenderSiege` (new variants);
  `OpenGroupEngagementsV1`, `CommandGroupV1`, and `EngagementGroupV1` (new);
  `EngagementStateV1::group`, `SideStateV1::confusion_carry`, and
  `SideStateV1::confusion_paid_to` (new fields);
  `SiegeEndCause::Surrendered` (new variant);
  `CohesionRuleV1::confusion_per_day` replaces `confusion`; `SCHEMA_VERSION`
  is 3. `JoinEngagement` refuses a joiner on an engagement group's shared
  side. Each outcome signal's `force_losses` carries, for a force an
  engagement group shares, only that engagement's losses on it (plus any
  dispersal in the boundary). A report's band for an engagement group's
  shared side is measured against `EngagementGroupV1::shared_opened_men`,
  the shared forces' men when the group opened. Activation refuses an
  engagement whose group is longer than the rulebook's `open_engagements`
  limit, an engagement whose group does not list the engagement itself or
  is not in ascending order, a side whose
  `confusion_carry` is not below `siege.day_minutes`, and a side whose
  `confusion_paid_to` is before the engagement opened or, outside a group,
  after its last step. A refused command is a recorded rejection
  (`canwu.military.command_rejected.v1`), as before.

The source-incompatible changes are the new public fields
(`DecisionTicketDraft::custody_addressed`,
`DecisionTicket::custody_addressed`,
`BoundaryPersonAvailabilityChange::cancelled_custody_tickets`,
`EngagementStateV1::group`, `SideStateV1::confusion_carry`, and
`SideStateV1::confusion_paid_to`), which break
a struct literal outside the workspace; the renamed
`CohesionRuleV1::confusion_per_day`; the new variants of
`ResourceOperationRequestV1`, `ResourceOperationKind`, `ProductionOperation`,
`FacilityProjectKind`, `MilitaryCommandV1`, and `SiegeEndCause`, which break
an exhaustive match; and `FacilityProjectKind` losing `Copy`. No `&mut self`
method is added to `Canwu`. The release is therefore a minor version.

Version 0.24.0 also changes these behaviours, which are visible to existing
code and runs:

- **Order confusion.** A rulebook that set `cohesion.confusion` must set
  `confusion_per_day`, and the unit changes with the name: the old figure
  was charged every step and scaled by the profile's `step_scale_bp`; the new
  one is a cost per rulebook day of fighting, charged at every step in
  proportion to the minutes fought. The downstream gap row (G-102) records
  what the old unit cost its host: one source cost at least 48 a day on a
  half-hour profile (`step_scale_bp` 10,000) and at least 23.04 a day on a
  1,440-minute profile (`step_scale_bp` 230,400), which are the costs of the
  smallest old figure, 1; its rulebook figure of 5 came to 5 a half-hour
  step and about 115 on such a day step. These figures are the row's, not
  recomputed here. With `confusion_per_day: 5` one source costs 5
  a day on both profiles. The synthetic rulebook of
  `canwu-military-reference-content` keeps the figure 50, now per day; its
  fixtures set no source of confusion, so their results do not change. A
  host `StepResolver` that charged `order_confusion` itself must stop, or
  the cost is charged twice.
- **Outcome signals of shared forces.** `force_losses` in an outcome signal
  is this engagement's losses on each force, plus any dispersal. For a lone
  engagement nothing changes.
- **Repairs.** A `Repair` project that 0.23.0 refused on a `Degraded` or
  `Damaged` facility is now admitted, without the `StopForRepair` choice
  first.
- **Facilities at condition 0.** A facility whose condition reaches 0, that
  stops for repair, or that retires now leaves the incident due index in the
  same operation; in 0.23.0 such an operation on a facility with an incident
  risk could be rejected by the index check.
- **A completed project no longer pins its facility.** State validation
  compared a completed project's result with the facility as it is now; it
  now compares the site and, while the facility is still at the result's
  generation, the capacity. A condition fall, an incident, a retirement, or
  a later project on a facility whose completed project is still in the
  root is therefore valid.
- **Decisions.** Nothing changes in the rules for a ticket without the
  mark: the same refusals, the same cancellation reasons
  (`decision_maker_unavailable`, `controller_authority_unavailable`, and
  `seat_rebound`), and the same serialized ticket. The decision commitment
  tag, and with it the commitment roots and hashes, changes for every run
  with decision state.

Upgrading from 0.23.0, for hosts and plugin authors:

- **Pin `=0.24.0`** for `canwu-api` and every extension. Nothing earlier
  loads.
- **Struct literals and matches.** Add `custody_addressed: None` to every
  `DecisionTicketDraft` and `DecisionTicket` struct literal, and
  `cancelled_custody_tickets: Vec::new()` to literals of
  `BoundaryPersonAvailabilityChange`. Add the `SetAccountCapacity` arm to
  exhaustive matches on `ResourceOperationRequestV1` and
  `ResourceOperationKind`, the `RecordFacilityCondition` arm on
  `ProductionOperation`, the `Expand { .. }` arm on `FacilityProjectKind`
  (and clone the kind where code copied it), and the `OpenGroupEngagements`,
  `SurrenderSiege`, and `Surrendered` arms on `MilitaryCommandV1` and
  `SiegeEndCause`. Military payload literals add `group: None` on an
  engagement and, on each side, `confusion_carry: 0` and `confusion_paid_to`
  set to the engagement's opening time.
- **A captor's question.** Open the ticket with
  `custody_addressed: Some(DecisionCustodyAddress::new(captor))`, assigned to
  the captive's own controller, with options that carry no command; check
  first with `PersonAvailability::is_held_by(&captor)` if the custody may
  have changed. Apply the answer in your own system when the ticket
  resolves. Read the endings from all three lists of an availability
  change: `cancelled_custody_tickets` (death, release, transfer) and
  `cancelled_tickets` (a captive who goes missing) on the captive's change,
  and `cancelled_controller_tickets` on the change of another person the
  ticket's controller acts for, when that person becomes unavailable. A
  move to another custodian of the same polity is a transfer and cancels
  the ticket, so open a new ticket that names the new custodian after it.
- **A store that grows or shrinks.** Queue
  `enqueue_resource_account_capacity` citing the current version of the
  record that proves the change, of a kind passed to `ResourcePlugin::new`.
  Send it while no completion lease locks the account's current revision,
  and take the next lease at the new revision: an account that receives a
  production execution's output stays locked for that execution's whole
  run. A host that modelled an enlarged store as a second account can keep
  one account and raise its capacity instead.
- **Wear, floods, and raids on a facility.** Write your own record of the
  cause, then send `RecordFacilityCondition` citing its current version,
  with `semantic_digest` set to
  `canonical_hash("canwu.production.provider-evidence.v1", &record)`, where
  `record` is the whole `canwu_api::DomainRecord` at the cited version, not
  its payload, and `lifecycle_after` chosen by the 250 ‰ line. To repair,
  create a `Repair` project straight on the `Degraded` or `Damaged`
  facility. To enlarge an `Operational` facility, create an `Expand` project
  whose `capacity_after` lists every capability.
- **A military host** renames `confusion` to `confusion_per_day` in its
  rulebook and sets the cost of one source per day; rebuilds its rulebook
  and scenario records with the 0.24.0 types (schema version 3); opens
  `OpenGroupEngagements` where two or more command groups of one side meet
  the same enemy forces without a shared command; sends `SurrenderSiege`
  when a garrison yields, then decides what its freed forces become; and
  tells a surrender from a storm by the siege's `end_cause`, since the
  assault's summary reads `AttackerPrevailed` with `site_fell` in both
  cases.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.24.0, and start new decision, resource, and production
  archives; nothing from 0.23.0 loads.

Known limits carried by this release:

- Custody-addressed tickets: the mark is set only at `Open`, so an existing
  ticket cannot become custody-addressed; such a ticket offers no command
  option, and the host applies the answer; the controller-authority
  exemption covers only a controller whose authority person is the decision
  maker, so a controller that acts for another unavailable person is still
  refused, and its ticket is cancelled with
  `controller_authority_unavailable` in that person's
  `cancelled_controller_tickets`; a captive who goes `Missing` is cancelled
  with `decision_maker_unavailable` in `cancelled_tickets`, not in the
  custody list; a captive who becomes a `Hostage` of the same custodian is
  available again, so that ticket ends with `custody_ended`, while a change
  between `Captive` and `Detained` under the same custodian keeps it; a
  transfer is
  detected only as a changed custodian, so the engine cannot tell a move
  within one polity from a move to another; a custody-addressed `Open` for a
  person not held by the named custodian is `InvalidDecision`, with no error
  code of its own.
- Account capacity change: only the host application sends it, and the
  engine checks that its evidence is current and of an allowed kind, not
  what the record says; a completion lease that locks the account's current
  revision refuses the change until the lease ends; a lowering counts the
  escrow of every open transfer that names the account at either end, also
  a transfer that is on its way back to another account, so it can refuse a
  capacity the stock would in fact fit; other credits may still fill the
  room a lowering left for stock in flight; a closed account's capacity
  cannot change.
- Facility condition and projects: a condition never rises through
  `RecordFacilityCondition`; a `Repairing`, planned, or retired facility
  takes no condition record; a worn `Operational` facility above 250 ‰ must
  record `Degraded` before a `Repair` is admitted; every completed project,
  an `Expand` included, returns the facility `Operational` at 1,000 ‰, so an
  expansion also restores the condition; a facility has one open project at
  a time, so it cannot be expanded while it is repaired; the evidence check
  is the record's currency, its digest, and a non-empty capability, never
  what the record says, and the binding's `kind` and `available_quantity`
  are not checked; an `Expand` names the whole capacity map, at most 64
  capabilities. Unchanged from earlier releases, and now stated in the
  crate README: while any of the allocations that overlap at a time is still
  `Reserved`, their sum may not exceed `FacilityAsset::usable_capacity`
  (the condition-adjusted capacity); once all of them are `Consumed`, the
  bound is the nominal capacity. `StartExecution` turns its allocations
  `Consumed` before the state is validated, so an execution whose
  allocations overlap no reserved one starts within the nominal capacity
  whatever the facility's condition or lifecycle. A host that wants a worn
  facility to take less work sizes its allocations by `usable_capacity`.
- Military: siege assaults are not grouped. The forces of a siege are not
  free, so a besieging side split into command groups still fights one
  assault, and a host that models the split keeps its own stand-in there.
  Every command group of an engagement group belongs to one owner, the
  shared side takes no joiner, and a command group too small to take a
  share of the shared men cannot open one. A host that holds the
  `expected_host_revision` of several engagements of a group reads them
  again after a shared-side input, order, or profile revision, which
  advances every open one. A held engagement is not stepped, so it closes
  only when the host resumes or abandons it: after a group-wide `Abandon`
  by the shared defenders of a grouped relief lifts the siege, a held
  engagement of the relief keeps the besiegers engaged in it until then.
  The "day" of `confusion_per_day` is the rulebook's `siege.day_minutes`. A
  resumed engagement starts its confusion afresh, so a held span costs
  nothing; a resumed member of a group does so for its own side only and
  keeps the shared side's paid-up-to time, since that side fought on in the
  other members. A confusion remainder below one cohesion point is never charged
  once the engagement closes, and a step records no separate trace of the
  confusion cost (its `cohesion_after` includes it).
  An assault closed by a surrender reads like a storm in its summary; the
  siege's `end_cause` tells them apart. A share of the shared forces is
  recomputed before every step, so it follows the losses of the day.

Version 0.23.0 is a pre-1.0 minor release. Its changes come from three
packages, each with its own proposal:

- [technology restore validation](proposals/technology-restore-validation.md)
  (`canwu-technology`: downstream gap G-95);
- [fiscal batch sets and aggregated evidence](proposals/fiscal-batch-sets-and-aggregated-evidence.md)
  (`canwu-fiscal`, and a guard in the unpublished reference integration
  `canwu-ming-fiscal-reference`: downstream gap G-96);
- [seat rebinding](proposals/seat-rebinding.md) (`canwu-sim`, `canwu-api`:
  downstream gap G-97).

What changed, in one list:

- **Technology restore validation on either run handle.**
  `canwu_technology::validate_technology_runtime_on(&run)` checks the
  technology state of a `Canwu` or a `CompactedCanwu`, including one restored
  from a continuation checkpoint or sealed, without reading any journal entry
  at or before the run's history cut (for each journal, the entries the run
  no longer holds). It checks every live technology record's invariants (the
  shared and per-kind caps, limits, references, and canonical payload
  continuations), the exact bodies they cite, generic evidence and the causal
  time cut of each observation, claim, and assessment, each consumed
  execution intent (consumed by one applied operation, naming the operation,
  result, and pending version, with the provider ingress and the finalizer's
  change checked when the run retains them), and published technology
  knowledge. The new trait `TechnologyRestoreAccess`, implemented for both
  handles, is what it reads. `validate_technology_runtime` keeps its
  signature: it is the full-journal mode, which also replays provenance and
  needs the full `Canwu`.
- **Sealed and restored runs decide technology operations as the
  uninterrupted run does.** Before, once a live claim or assessment cited, as
  generic evidence, a record version that a seal or a continuation restore
  had dropped, every later technology operation on that run was rejected
  while the uninterrupted run applied it, and the checkpoint hashes parted;
  and once a rule read a body through a superseded version (a
  transmission's source implementation, moved onto a renewed
  qualification), every later boundary with a technology operation failed
  on that run. The plugin now reads a cited version through
  `SimulationView::replay_stable_domain_record_version` (the record's
  committed current version, or an initial-scenario version), and accepts
  any other cited version by its identity: a committed boundary established
  it, it is not version zero, its record is current, and it is older than
  the current version and comes from a boundary no later than the current
  version's; its time is that boundary's. A new operation's exact citation
  must resolve replay-stably or be a body the plugin's loaded state holds.
  A runtime technology record's payload continuation now also declares what
  each cited version of a supersedable kind (program, execution intent,
  capability qualification, asset binding, implementation, adoption,
  transmission) declares, so the kernel keeps every body the plugin loads
  while the citing record is current. Both validators apply the same
  identity rule and check the same continuation, and the full validator
  replays each boundary through the same reads.
- **Fiscal batch sets.** `FiscalActionBatchSet { batches }` (1 to
  `MAX_FISCAL_BATCH_SET_BATCHES`, 64, batches; at most
  `MAX_FISCAL_BATCH_SET_JSON_BYTES`, 16 MiB, and 65,536 entries in all) is
  the payload of the new command `apply_fiscal_action_set_v1`
  (`APPLY_FISCAL_ACTION_SET_COMMAND`, `fiscal_action_set_command`). Admission
  admits each batch as the batch command does, under the one command issuer,
  and queues one `fiscal_action_v1` packet per batch, so several offices'
  batches settle in one round of two boundaries; a refusal rejects the whole
  set and begins with `batch N:`. The set command also admits a decision in
  the deciding person's own name (`DecisionOrigin::Actor { actor }` with
  command subject `EntityRef::Person(actor)`), resolved as that person
  issuing directly: the principal or acting role he holds under each
  binding, never the institution role. `apply_fiscal_action_v1` keeps
  0.22.1's rule.
- **Aggregated fiscal execution evidence.** `FiscalExecutionEvidence` gains
  `parts: Vec<FiscalExecutionEvidencePart>` (scope, request, quantity; at
  most `MAX_FISCAL_EVIDENCE_PARTS`, 4,096, one per scope, summing to
  `quantity`, with the top-level scope and request empty). One record
  version is cited by one receipt per scope, each settling its scope's part
  at the part's quantity; an exact version settles at most one receipt in
  each scope it names. A receipt whose part names an unknown scope or
  request (`request_unknown`), whose scope has no part or whose part names
  another request (`claim_mismatch`), or whose part asks more than its
  request (`quantity_exceeded`) is a recorded refusal, never a failed
  boundary. The unpublished reference integration's
  `enqueue_reference_execution_result` refuses aggregated evidence: its
  adapter records per-scope results.
- **The run's seat can move to another person.** `rebind_seat(request)` on
  `Simulation`, `CompactedSimulation`, `Canwu` (through `gated!`), and
  `CompactedCanwu` queues a `SeatRebindingRequest` (seat, new person,
  optional controller and permission profile, expected revision and
  current time) as canonical host ingress,
  `IngressPayload::SeatRebinding`. The boundary that admits it decides it
  before any other ingress it admits, from committed state: applied, the
  new binding is in force from that boundary and the seat's open tickets
  whose controller acts for the previous person are cancelled with
  `seat_rebound` (`SEAT_REBOUND_REASON`); an unknown, dead, or missing
  person, a stale revision, or an unchanged binding is a recorded rejection
  that changes nothing else. A detained or captive person may hold the seat;
  the command gates refuse their commands until they are free.
  `BoundaryRecord::seat_rebindings` and `BoundaryReceipt::seat_rebindings`
  carry each outcome (`BoundarySeatRebinding`, `SeatRebindingOutcome`).
- **The seat binding in force.** `seat_binding()` on every handle returns
  it. The human-only command gate, the actor-bound viewer (`viewer`,
  `viewer_for_actor`), and snapshot validation of every command attempt read
  it instead of `run_configuration().seat_binding`, which, with the
  manifest, stays as declared.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.23.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.23.0"` and the
same version of every extension. Nothing written by 0.22.1 is read by
0.23.0. There is no migration: the exact engine-version check refuses every
0.22.1 snapshot, checkpoint journal, paged checkpoint, continuation
checkpoint, replay journal, evidence segment, and scenario that records its
engine version, and a run that registers the technology or fiscal plugin
would also be refused by that plugin's semantic hash. Retain the 0.22.1
engine to read 0.22.1 data.

Formats and hashes that change:

| Item | 0.22.1 | 0.23.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation-checkpoint formats; state revision, admission cursor, and exact replay formats | 9, 8, 6, 7, 4; 3, 3, 3 | the same | no format number changes; the engine version in every checkpoint hash changes, as with any version change |
| `canwu-technology` plugin semantic hash | `8b4703e2…ce3a` | `adab965f…d44d` | BLAKE3 of the string recorded in the proposal; the plugin version follows the crate version |
| Runtime technology record payload continuation | the versions the record cites exactly | also what each cited version of a supersedable kind declares | no state shape or record schema changes; the same operations write larger payloads, so different record and checkpoint hashes |
| `canwu-fiscal` plugin identity | `0.5.0-experimental`, semantic hash `e3ed464e…db72` | `0.6.0-experimental`, semantic hash `8b370085…9afe` | the descriptor gains `apply_fiscal_action_set_v1`, so the plugin semantic environment, and every checkpoint hash of a run that registers the fiscal plugin, changes; no fiscal record, settlement or receipts packet, or format number changes |
| `FiscalExecutionEvidence` (the adapter-result payload a receipt cites) | one scope and request | also `parts`, written only when non-empty; scope and request written only when non-empty | per-scope evidence serializes byte for byte as in 0.22.1; aggregated evidence has no 0.22.1 form |
| Ingress record `seat_rebinding` (`IngressPayload::SeatRebinding`) | — | new variant | written only by a run that rebinds its seat |
| `BoundaryRecord::seat_rebindings`, `BoundaryReceipt::seat_rebindings` | — | new field, omitted while empty | a member of the boundary hash material (`canwu.boundary-record.v1`), so of the boundary chain and the authoritative state hash |
| `SimulationSnapshot::rebound_seat` (in snapshots, checkpoint journals, paged checkpoints, and continuation checkpoints) | — | new field, present only while a rebound binding is in force | a member of the checkpoint hash material (`canwu.checkpoint.v4`), and of no commitment root |

A run that never rebinds its seat writes none of the three seat items, so
its bytes and its state, boundary, and checkpoint hashes are what they would
be without them. A receipt citing aggregated evidence records that one
version in `external_evidence`, so its books equal the per-scope path's but
for those citations, and the ledger records and every hash over them differ
from the per-scope path's: a departure from the equal state hash that
downstream gap G-96 asks for, named in the proposal. A set leaves the fiscal
state of the same batches sent in successive rounds when they change
disjoint records; the run's attempts, ingress, revisions, and boundaries
differ. Semantic identities that differ from 0.22.1: `canwu-technology` and
`canwu-fiscal`. The other first-party plugins keep their semantic hash
constants; as with any version change, first-party plugins that take their
plugin version from the crate version report a new one.

New and changed public contracts, by crate:

- `canwu-technology`: `TechnologyRestoreAccess` (new trait, object safe,
  implemented for `Canwu` and `CompactedCanwu`; its reads are trusted-host
  reads of ground truth) and `validate_technology_runtime_on` (new
  function), both re-exported at the crate root.
  `validate_technology_runtime` keeps its signature and is the full-journal
  mode; it accepts by the identity rule what the plugin now accepts.
  Refusals use `ErrorCode::InvalidDomainRecord`, as before. The crate also
  gains a Cargo feature, `continuation-gate` (off by default), a release-test
  hook that only turns on `canwu-api/continuation-gate` so the crate's own
  tests can expect the gate's panic. Like `canwu-api`'s, it is not part of
  the supported API, and applications must never enable it.
- `canwu-fiscal`: `FiscalActionBatchSet`, `fiscal_action_set_command`,
  `APPLY_FISCAL_ACTION_SET_COMMAND`, `MAX_FISCAL_BATCH_SET_BATCHES`,
  `MAX_FISCAL_BATCH_SET_JSON_BYTES`, `FiscalExecutionEvidencePart`, and
  `MAX_FISCAL_EVIDENCE_PARTS` (new); `FiscalExecutionEvidence::parts` (new
  field). A set is one command: whatever admission refuses rejects it whole
  as a recorded command attempt (`InvalidPayload` for its size, its batch
  count, its entries in all, or an action ID named twice for one target
  across its batches; for a batch, the batch command's refusal after
  `batch N:`). Receipts citing aggregated evidence are refused, each with one
  `canwu.fiscal.ingress_rejected.v1` event while the packet's other receipts
  settle, as `request_unknown`, `claim_mismatch` (also for malformed
  aggregated evidence), `quantity_exceeded`, `evidence_reused`, or
  `operation_reused`.
- `canwu-sim`, re-exported by `canwu-api`: `SeatRebindingRequest` (with
  `new`, `with_controller`, and `with_permission_profile`),
  `BoundarySeatRebinding`, `SeatRebindingOutcome`, and
  `SEAT_REBOUND_REASON` (new); `IngressPayload::SeatRebinding` and
  `BoundaryIngressKind::SeatRebinding` (new variants);
  `BoundaryRecord::seat_rebindings`, `BoundaryReceipt::seat_rebindings`, and
  `SimulationSnapshot::rebound_seat` (new fields); `rebind_seat` and
  `seat_binding` on `Simulation` and `CompactedSimulation`. The call refuses,
  queuing nothing, before the runtime is ready, after direct command history
  (`MixedCommandIngress`), in a read-only run (`InteractionReadOnly`), for a
  run without a declared seat binding, another seat, or a seat bound to an
  institution without a person (`InvalidAuthority`), for non-canonical IDs
  (`InvalidPayload`), while another rebinding of the seat is queued
  (`IdempotencyConflict`), and for a stale time or revision; an identical
  queued request returns its receipt. Load refuses with `InvalidSnapshot` a
  rebinding record that is not canonical, a boundary whose evidence
  disagrees with the deterministic outcome or cancellations, and a persisted
  binding that does not follow the history or, in a continuation, does not
  reproduce the checkpoint hash.
- `canwu-api`: `Canwu::rebind_seat` (a new `&mut self` method, through
  `gated!`), `CompactedCanwu::rebind_seat`, and `seat_binding()` on both;
  the viewer principal reads the binding in force. `CanwuRun` is unchanged.

The source-incompatible changes are the new public fields
(`FiscalExecutionEvidence::parts`, `BoundaryRecord::seat_rebindings`,
`BoundaryReceipt::seat_rebindings`, and `SimulationSnapshot::rebound_seat`),
which break a struct literal outside the workspace, and the new variants
`IngressPayload::SeatRebinding` and `BoundaryIngressKind::SeatRebinding`,
which break an exhaustive match (neither enum is `#[non_exhaustive]`). One
`&mut self` method is added to `Canwu`, `rebind_seat`, through `gated!`.
The release is therefore a minor version.

Version 0.23.0 also changes these behaviours, which are visible to existing
code and runs:

- **Technology, on an uninterrupted run.** A generic citation of a version
  no boundary wrote, but that obeys the identity rule, is accepted, as a
  sealed run must accept it. A new operation's exact citation of a
  superseded version that no current technology record holds is rejected
  (`invalid_domain_record`), where the run used to apply it. A provider
  result whose intent's program version is no longer current is rejected
  with the same code and a different message. A citation of a version that
  owner-authorized maintenance wrote earlier in the same boundary is
  rejected; only committed versions resolve, and a command cannot name such
  a version before it is written. A rejected provider operation's outcome
  names no intent unless the result names an execution intent the run
  holds, or a current one. A record's payload is larger by the versions its
  continuation adds (an adoption citing four implementations, each with a
  qualification and two assets, declares about 20 versions, some 3.6 KB),
  so a record near the 16 KiB technology payload limit
  (`TechnologyLimitsV1::max_payload_bytes`) can now pass it and be rejected.
- **Fiscal decisions in a person's own name.** In 0.22.1 every fiscal
  admission of a decision required the institution its binding, audit
  binding, or appointment policy names as the decision's command subject.
  A controller whose authority is an actor and whose command subject is that
  same person now holds the person's fiscal roles in any set command a
  ticket offers it, even a one-batch set; it holds nothing the person does
  not hold when issuing directly, and the decision kernel's checks are
  unchanged. The batch command keeps 0.22.1's rule.
- **The seat gates read the binding in force.** The human-only command gate,
  the actor-bound viewer, and load validation of each command attempt read
  `seat_binding()`; on a run that never rebinds it is the configured binding,
  so nothing changes there.

Upgrading from 0.22.1, for hosts and plugin authors:

- **Pin `=0.23.0`** for `canwu-api` and every extension. Nothing earlier
  loads.
- **Struct literals and matches.** Add `parts: Vec::new()` to every
  `FiscalExecutionEvidence` struct literal. Add the `SeatRebinding` arm to
  exhaustive matches on `IngressPayload` and `BoundaryIngressKind`, and the
  new field to literals of `BoundaryRecord` and `BoundaryReceipt`
  (`seat_rebindings: Vec::new()`) and of `SimulationSnapshot`
  (`rebound_seat: None`).
- **Continuation restores.** Restore a continuation checkpoint through
  `from_continuation_checkpoint_verified` with the continuation hash stored
  at the save. A continuation's authoritative state hash does not cover the
  seat binding in force, so pinning only the state hash does not protect the
  seat. On a run that registers the technology plugin, call
  `validate_technology_runtime_on(&run)` after the restore, and on a sealed
  run when you validate it.
- **Technology content** that cites, in a new operation's exact field, a
  superseded version no current technology record holds now gets a
  rejection; cite the current version. Check again records whose payloads
  come near the 16 KiB limit.
- **A fiscal host** that keeps batch commands and per-scope evidence changes
  nothing else. To settle a person's offices in one round, send their
  batches as one set (`fiscal_action_set_command`); where the person decides
  through decisions, register a controller with `DecisionAuthority::Actor`
  and the same person as command subject and offer it the set command, and
  choose which tickets offer one, since such a controller holds the
  person's fiscal roles in any set command a ticket offers it. Where one
  operation serves several scopes, write one aggregated
  `FiscalExecutionEvidence` with one part per scope and send one receipt per
  scope citing it.
- **A seat host** reads the seat's person from `seat_binding()` instead of
  `run_configuration().seat_binding`. When the seat's person dies, queue
  `rebind_seat` with the heir at the current revision and time, and
  continue the cancelled tickets by seat succession (`parent_ticket`).
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.23.0; nothing from 0.22.1 loads.

Known limits carried by this release, each stated in its proposal:

- Technology
  ([known limits](proposals/technology-restore-validation.md#known-limits)):
  the restore validator does not replay provenance, so operation outcomes
  before the cut are not recomputed (a host that needs that keeps a full
  save and runs `validate_technology_runtime`); before the cut, a consumed
  intent's provider ingress and finalizer change are not read, and what the
  run held there is covered by the continuation hash the host stored, or by
  the sealed segments; a forged identity of an older version of a current
  record that obeys the identity rule cannot be told from a real one
  without the full journal, so the plugin and both validators accept it on
  every handle, and its time is the forged boundary's, which can be earlier
  than the record existed (when owner-authorized maintenance updates a
  record earlier in the boundary, the full validator's replay may refuse a
  forged identity of it that the plugin accepted; technology registers no
  maintenance); `TechnologyRestoreAccess` is an open trait, so an outside
  implementor must add any read a later release adds.
- Fiscal
  ([known limits](proposals/fiscal-batch-sets-and-aggregated-evidence.md#known-limits)):
  an own-name controller holds the person's fiscal roles in any set command
  a ticket offers it, even a one-batch set, so the host decides which
  tickets offer one; a set has one issuer, so offices held by different
  persons take one set per person, and where those persons decide through
  decisions each person's decision still takes its own round; the reference
  integration's boundary system does not yet skip aggregated evidence, so
  aggregated evidence sent to it as raw plugin ingress can still fail that
  boundary, as invalid evidence could in 0.22.1; aggregated evidence saves
  evidence records and ingress, not ledger writes, since each scope still
  takes its own receipt.
- Seat rebinding ([known limits](proposals/seat-rebinding.md#known-limits)):
  a run with direct command history cannot rebind (`MixedCommandIngress`),
  and read-only and replay-purpose runs cannot rebind
  (`InteractionReadOnly`), so a replay-purpose run keeps its configured
  binding; a boundary-window summary counts a seat rebinding under the
  command class, so a host that sets apart player commands filters on kind
  (`BoundaryIngressKind::SeatRebinding`); one rebinding per seat may be
  queued at a time, and a retry after its boundary is refused at the call as
  stale; a rebinding changes the person, controller, and permission profile
  only, never the seat or its institution, and cancels tickets only when the
  person changes, for the seat's controllers that act for the previous
  person (the host continues them through seat succession); a seat bound to
  an institution without a person cannot be rebound (`InvalidAuthority`); a
  continuation's authoritative state hash does not cover the binding in
  force, so restore continuations through
  `from_continuation_checkpoint_verified` with the stored continuation hash;
  `CanwuRun` does not gain `rebind_seat`.

Version 0.22.1 is a pre-1.0 patch release. Its change comes from one
package, with its own proposal:

- [bounded knowledge pages](proposals/bounded-knowledge-pages.md)
  (`canwu-knowledge`, rustdoc in `canwu-sim`: downstream gap G-94).

What changed:

- **Knowledge pages cost the page.** A knowledge page
  (`SimulationView::knowledge_records`, `admin_query_knowledge`,
  `CanwuViewer::query_knowledge`) no longer reads the holder's whole
  history. Each holder ledger keeps a page index by schema and
  `(learned_at, local)`, a set of unresolved relation targets that
  admission keeps empty, and the running hash of its read cut's projection
  root; a page seeks past `learned_after` and its cursor and reads what it
  returns plus what its subject filter skips, and deriving the cut reads no
  entry. Every page, `next` cursor, read cut, and refusal is what 0.22.0
  returned, and the root's material is unchanged byte for byte. Costs
  moved: a commit that clears (retention) or removes an entry re-hashes
  the holder's views after the hash copy before it (one copy per 256
  views); an existing
  body given to a holder below its highest global ID does the same; each
  admission encodes and hashes its view (about 3 µs) and decoding re-hashes
  every view; memory grows by about 10% per entry and 9 KB per holder. On a
  10,000-entry holder a `learned_after` page went from about 29 ms to 7 µs
  in a release build.

Formats: none change. No public item is added, removed, or changed, and no
snapshot, checkpoint, journal, record, schema, plugin descriptor, semantic
hash, or format number changes. The read cut's `holder_projection_root` is
byte-identical to 0.22.0's, so the read cuts that `canwu-correspondence`
and `canwu-law` store are what 0.22.0 computes for the same run, and so is
every record and evidence hash over them. No `&mut self` method is
added to `Canwu`, so `gated!` is unchanged. As with any version change, the
engine version in every checkpoint hash changes, first-party plugins that
take their plugin version from the crate version report a new one, and the
exact engine-version check rejects 0.22.0 saves; retain the 0.22.0 engine
to read them.

Upgrading from 0.22.0:

- **Pin `=0.22.1`** for `canwu-api` and every extension. Nothing earlier
  loads.
- No code changes: pages answer as before, faster. A host or plugin that
  kept its own cache of knowledge pages, or avoided a page only for its
  cost, can page again.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.22.1; nothing from 0.22.0 loads.

Known limits:

- A page that filters by subject reads the entries of its schemas and time
  range that lack the subject; only schema, `learned_after`, the cursor,
  `learned_at_or_before`, and `CurrentHeads` are seeks. A page that names no
  schema seeks once per schema the holder has ever held.
- A commit that clears or removes an entry re-hashes the holder's views
  after the hash copy before it, once per holder, whether or not anything
  pages the holder: clearing an old entry under a long `Keep` history costs
  that history once, at that commit (0.22.0 paid it on every page). An
  existing body given to a holder below its highest global ID costs the
  same from that entry.
- An admission above the holder's highest global ID encodes and hashes its
  entry's view (about 3 µs more per entry), decoding re-hashes every
  entry's view (median +14% on a measured 3.7 MB ledger) and load
  validation's journal replay does it again for the ledger it rebuilds, and
  memory grows by about 10% per entry and 9 KB per holder.

Version 0.22.0 is a pre-1.0 minor release. Its changes come from one
package, with its own proposal:

- [host-side targeted reads](proposals/host-side-targeted-reads.md)
  (`canwu-knowledge`, `canwu-sim`, `canwu-api`, `canwu-resource`: downstream
  gaps G-92 and G-93).

What changed, in one list:

- **Current knowledge records on the run handles.** `knowledge_heads(holder,
  kind, subjects)` on `Simulation`, `CompactedSimulation`, `Canwu`,
  `CompactedCanwu`, and `CanwuRun` returns, from the committed ledger, what
  `SimulationView::knowledge_heads` returns in a boundary for the same
  committed state (at most 64 (`KnowledgeLimitsV1::relations_per_record`)
  global IDs, ascending, the newest when more match; `KnowledgeLimitExceeded`
  past that many subjects).
  `knowledge_current_records(holder, kind, subjects)` iterates the same
  current records, newest first, as the holder-relative
  `KnowledgeRecordView`s a `CurrentHeads` page returns; sorting them by
  `(learned_at, id)` gives the page's order. Both read the holder's index of
  current records and compute no read cut or projection hash, unlike
  `admin_query_knowledge`, which a host keeps for a page bound to a cursor.
  `HolderLedger::current_record_views` is the ledger-level read.
- **Two record reads on the run handles.** `domain_record_shared(reference)`
  returns the run's own shared copy of a record (`Arc<DomainRecord>`); a run
  and its forks share the copy of a record no write has touched since, so
  `Arc::ptr_eq` tells a host whether a record it kept is unchanged.
  `domain_records_of_kind(kind)` iterates the current records of one kind in
  reference order without walking the rest.
- **The resource reader over a run handle.**
  `ResourceRootReader::load_run(run)` reads the live root of any `CanwuRun`;
  `attach`, `attach_live`, and `attach_custodian_accounts` attach what they
  name, as in a boundary, and the new `attach_all` the whole root. For the
  same committed state and requests the reader holds what
  `ResourceRootReader::load(view)` holds. `resource_state` reads through it
  and lists the buckets by kind instead of walking every record; the helpers
  `resource_allocation_leg`, `exact_resource_allocation_leg`,
  `resource_consumption`, `exact_resource_consumption`,
  `resource_operation_outcome`, `exact_resource_operation_outcome`,
  `exact_resource_fulfillment`, `resource_access_grant_status`,
  `resource_completion_certificate`, `resource_completion_grant`, and
  `resource_completion_status` read the live root and the records they
  name. They no longer run the whole root's integrity checks: a malformed bucket
  they do not read, a ledger that disagrees with the stored entries, or a
  broken demand closure no longer turns their answer into `None` or an
  error; a host that relied on a helper to detect corruption calls
  `resource_state` or `validate_resource_runtime`.
- **The `verify-targeted-reads` feature** of `canwu-resource`, off by
  default: each of those helpers also reads the whole root and panics when
  the answers differ, so each such call costs a whole-root read. Canwu's own
  test runs enable it (a path-only dev-dependency of `canwu-resource` on
  itself and of `canwu-production`, `canwu-economy-reference`, and
  `canwu-force-supply-reference`; Cargo does not publish path-only
  dev-dependencies), so
  `cargo test --workspace` checks every targeted read; an application
  leaves it off and meets no such panic.
- **Incremental re-attach.** `ResourceRootReader::keep` turns a reader into
  a `KeptResourceRoot` that borrows nothing; `ResourceRootReader::reattach(run,
  kept)` repeats its requests on the run's current root, decoding only the
  buckets whose records the run no longer shares with the kept root, and
  nothing when the live root and every bucket it read are unchanged
  (O(buckets read) lookups). After the live root changes, which nearly every
  step that settles resource work does, a re-attach decodes the live root
  and the changed buckets but attaches every record its requests reach
  again from the kept decodes: O(attached records), for a whole root
  cheaper than a whole read but not O(changed). A host that needs work in
  proportion to what changed reads targeted records. A request that failed
  on the kept reader is repeated, so a re-attach fails where a fresh read
  fails. `ResourceRootReader::buckets_decoded` reports how many buckets a
  reader decoded: a diagnostic that depends on the host process's history
  (forks share records, a reload copies them) and must never feed a
  simulation input. Measured once in a debug build on a root of 1,644 buckets
  (indicative, not a guarantee): a whole read 65 ms; `load_run` with one attach
  0.13 ms; a re-attach with nothing changed 5.4 ms; after a step that
  changed 2 buckets, 22 ms. Release builds were not measured.

Formats: none change. No snapshot, checkpoint, journal, record, schema,
plugin descriptor, semantic hash, or format number; the reads are outside
every boundary and change no state. No `&mut self` method is added to
`Canwu`, so `gated!` is unchanged. As with any version change, the engine
version in every checkpoint hash changes, first-party plugins that take
their plugin version from the crate version report a new one, and the exact
engine-version check rejects 0.21.0 saves; retain the 0.21.0 engine to
read them.

Upgrading from 0.21.0:

- **Pin `=0.22.0`** for `canwu-api` and every extension. Nothing earlier
  loads.
- An implementation of `CanwuRun` outside `canwu-api` adds
  `knowledge_heads`, `knowledge_current_records`, `domain_record_shared`, and
  `domain_records_of_kind` (the iterators boxed, as `domain_records` is).
  `domain_record_shared` returns the very allocation `domain_record` reads,
  and every write of a record makes a new one: an implementation that
  returns another copy (fresh per call, or cached by version) is read
  correctly by `ResourceRootReader`, which checks the allocation, but lets a
  kept reader reuse nothing.
- The reads are trusted-host reads: the knowledge reads answer for any
  holder with payloads, and the resource reader is every custodian's ground
  truth. A host selects what belongs to an actor before anything reaches it;
  actors keep `CanwuViewer::query_knowledge` and `resource_report`.
- A host that used one of the eleven helpers to detect a corrupt resource
  root calls `resource_state` or `validate_resource_runtime`; the helpers now
  answer from the records they name.
- A host that kept decoded resource roots, or a holder's current records,
  by comparing the records they were read from replaces that with
  `keep` / `reattach` and the knowledge reads. A kept root is host memory and
  is never saved: after a restore everything is read again.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.22.0; nothing from 0.21.0 loads.

Known limits:

- In a boundary, `SimulationView::knowledge_records` pages still hash the
  holder's history; this release changes no `SimulationView` read. (Lifted
  in 0.22.1 by [bounded knowledge pages](proposals/bounded-knowledge-pages.md),
  G-94.)
- A kept root reuses decodes only of records it read through a run handle
  that the run still shares; one kept from a view reader re-reads everything.
- `resource_operation_outcome_by_id`, `latest_resource_fulfillment`,
  `exact_resource_completion_certificate`, `resource_report`,
  `resource_observation_witness`, and the validation helpers still read the
  whole root.

Version 0.21.0 is a pre-1.0 minor release. Its changes come from the
packages that close every downstream gap filed against 0.20.0, each with its
own proposal:

- [decision ticket option bias](proposals/decision-ticket-option-bias.md)
  (`canwu-decision`, `canwu-sim`: downstream gap G-84);
- [movement executions keep only the bookings that bear on their legs](proposals/movement-kept-bookings.md)
  (`canwu-movement`: downstream gap G-83);
- [fiscal archive after a continuation restore](proposals/fiscal-archive-after-continuation-restore.md)
  (`canwu-sim`, `canwu-fiscal`: downstream gap G-91);
- [military engagement revisions](proposals/military-engagement-revisions.md)
  (`canwu-military`: downstream gaps G-85 to G-90).

The release's continuation gate also found engine finding E-55, present since
0.20.0 in the unpublished `canwu-force-supply-reference`, fixed in this release
(below).

What changed, in one list:

- **Ticket option bias.** A `DecisionOption` carries `bias: i64`, written by
  the ticket's drafter at `Open` or `ReplaceOptions`
  (`DecisionOption::with_bias`), zero and omitted when the option has none.
  `WeightedUtilityEvaluator` adds it to the policy's own bias for the option
  (`with_option_bias`) and records the sum, unweighted, as
  `DecisionOptionEvaluation::bias` beside the factor lines;
  `WeightedUtilityPolicy` and `GuardedUtilityPolicy` score through it, in the
  guarded policy before the near-equivalence margin. The ticket's bias is
  ticket content, not policy configuration: the guarded policy's semantic
  hash is unchanged, so one controller serves every ticket of a decision
  maker whatever the tickets' biases. The decision commitment is
  `canwu.commitment.decisions.v4`, `COMMITMENT_FORMAT_VERSION` is 8, and
  `DECISION_ARCHIVE_FORMAT_VERSION` is 2.
- **Kept bookings.** A transport execution keeps only the bookings that
  still bear on its legs: requested or confirmed, consumed by the leg under
  way, or lost (failed, expired, or revoked) for a leg of the active revision
  that has not departed. Every other booking is closed and leaves the
  execution, and its binding the runtime, in the step that closed it (the
  replacing `RequestBooking`, the arrival or failure, the release,
  cancellation, reroute, or close); a consumed booking's quantity moves to
  `MovementState::retired_consumption`, so the pool's `consumed` stays
  counted. `MovementLimitsV1::CURRENT.bookings_per_execution` bounds what an
  execution keeps at once and is raised from 16 to 64; a new
  `bookings_per_runtime` (16,384) bounds the runtime's kept bookings.
  `MOVEMENT_SEMANTIC_HASH` changes; no format number does.
- **A continuation restore is not a seal.** `sealed_evidence_cursor()` (on
  `Simulation`, `CompactedSimulation`, `Canwu`, `CompactedCanwu`, and
  `CanwuRun`) answers where the run's own last seal ended and is `None` until
  a run seals after it is created or restored; in 0.20.0 a run restored from
  a continuation checkpoint answered the checkpoint's settled cut. So
  `prepare_fiscal_archive` no longer refuses, as
  `FiscalArchiveError::UnsealedCitations`, a book citing a version
  established after a continuation restore on a run that has not sealed
  since; a run that has sealed is refused past its own last seal as before.
  `canwu-fiscal` changes no code, only its rustdoc and README.
- **The military report queue.** `canwu-military` queues
  a report item only for an engagement, siege, or crossing whose sides name a
  holder, so a host that names no report holder writes the combat registry
  at most once in a stepping boundary (0.20.0 wrote it twice: the queue
  filled in phase 7 and drained in phase 13).
- **Engagement time limit.**
  `OpenEngagementV1::max_minutes: Option<u32>` opens a fight shorter than its
  kind's rule (`None` takes the kind's; a value must be from 1 to the kind
  rule's, else a recorded `ValueOutOfRange` rejection);
  `EngagementStateV1::max_minutes: u32` holds the duration resolved at the
  opening, and the step reads it. A fight the plugin opens (an assault, a
  sortie, a ferry or bridgehead fight) takes its kind's.
- **Siege join and release.**
  `MilitaryCommandV1::JoinSiege { siege, expected_host_revision, side, forces }`
  adds free forces at the site to a siege's besiegers or defenders, as
  `JoinEngagement` does for a fight; while the siege's assault or sortie is
  in progress the joining forces also enter that fight on the matching side.
  A siege's two sides have different owners: `JoinSiege` refuses a force of
  the opposite side's owner, and `InvestSite` now refuses besiegers and
  defenders of one owner. `ReviseSiegeV1::release: Vec<ForceId>`
  takes forces off either side, free to be placed in the same boundary
  (`PlaceForce` after the release in one admission order); a release that
  would leave no besieger is refused (`LiftSiege` ends a siege), and one that
  leaves no defender lets the next siege day find the place `Abandoned` with
  nobody dispersed. Every change to a siege's sides is a siege command naming
  the siege's `expected_host_revision`.
- **Revised crossing defenders.**
  `MilitaryCommandV1::ReviseCrossing` gains `defenders: Option<Vec<ForceId>>`,
  which replaces the defending list under the checks `OrderCrossing` applies
  (within `forces_per_side`, none named twice, not the crossing force, each
  registered, active, and at the far bank), from a trusted issuer or the
  crossing force's controller, who may name any list, or else from an issuer
  who controls a force on the old or new list and every registered force the
  revision removes; the next landed wave's bridgehead fight takes the free defenders from
  the revised list.
- **The timed step.** A public plugin ingress,
  `military_timed_step_v1` (`MILITARY_TIMED_STEP_INGRESS`, class
  `ScheduledSystem`, payload `Null`), that the host queues on its run handle
  due at a named time with `enqueue_plugin_ingress(timed_step_ingress(due_at))`;
  the boundary at that instant admits it with the host's other ingress, and
  the settle system treats it as a step packet with `up_to` at the boundary's
  time, so a host that steps once a day adds no boundary of its own. The wake
  system schedules nothing in a boundary that admitted a step packet of
  either kind (its contract reads `core_ingress`), so the default `Daily`
  wake cadence may stay. The host may withdraw a pending timed step with
  `cancel_plugin_ingress`. `SCHEMA_VERSION` is 2 and the plugin descriptor
  version `0.21.0`.
- **The force-supply reference keeps the force versions it cites (engine
  finding E-55).** The reference root cited earlier versions of itself in
  its completion state (an acquisition's evidence, a local grant's target,
  an activation certificate's target) but declared none, so the first seal
  after a write superseded such a version dropped it, and a later
  first-time declaration of it by the resource's hot terminal bucket was
  refused at the next seal (`ArchiveNotReady`). The root now declares those
  versions identity-only while a live acquisition, grant, or certificate
  cites them (released, rejected, and expired ones excluded), and an
  acquisition or grant that cites a force version the root has not written
  is a recorded rejection. `canwu-force-supply-reference` is not published;
  its root format moves 2 → 3 (a required
  `canwu_identity_evidence_dependencies`), and its runtime record schema and
  `FORCE_SUPPLY_SEMANTIC_HASH` change.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.21.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.21.0"` and the
same version of every extension. Nothing written by 0.20.0 is read by
0.21.0. There is no migration and no decoding of an old shape: the exact
engine-version check refuses every 0.20.0 snapshot, checkpoint journal, paged
checkpoint, continuation checkpoint, replay journal, evidence segment, and
scenario that records its engine version; a commitment at format 7, a
decision archive blob or receipt at format 1, and a military payload at
schema version 1 are refused by their format as well; a run with the movement
or military plugin would also be refused by its semantic hash, and a movement
runtime that keeps a closed booking by `MovementState::validate`. A scenario
built with 0.20.0 types is rebuilt with the 0.21.0 types: a `DecisionOption`
struct literal lists `bias`, a `MovementLimitsV1` literal
`bookings_per_runtime`, and the military payloads their new fields. Retain
the 0.20.0 engine to read 0.20.0 data.

Formats and schemas that change, each deliberately versioned:

| Item | 0.20.0 | 0.21.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation-checkpoint formats | 9, 7, 6, 7, 4 | 9, 8, 6, 7, 4 | commitment 8 commits to decision state through `canwu.commitment.decisions.v4`; the other four keep their shape; the engine version in every checkpoint hash changes |
| Decision commitment | `canwu.commitment.decisions.v3` | `canwu.commitment.decisions.v4` | the same inputs (the controllers, the hot-history root, the archive receipt root, the admission batch); the new tag marks that the committed tickets carry option biases; a format 7 snapshot, checkpoint, or replay journal is refused by its format as well as its engine version |
| `DecisionOption` (in `DecisionTicketDraft`, `ReplaceOptions`, and `DecisionTicket`: decision ingress, replay journal, snapshot and checkpoint decision state, continuation checkpoint, hot history, archive blobs) | — | — | `bias: i64`, omitted when zero; strict loading refuses an explicit `"bias": 0` as a non-canonical encoding |
| `DecisionOptionEvaluation::bias` (in `PolicyDecision` and `DecisionTrace`) | the evaluator's bias | the evaluator's bias plus the option's | the same field and encoding, omitted when the sum is zero |
| `DECISION_ARCHIVE_FORMAT_VERSION` (archive blob, receipt, verified archive commit) | 1 | 2 | an archived ticket's options carry their bias; a blob records no engine version, so its format alone names its shape, and a format 1 blob or receipt is refused |
| `GuardedUtilityPolicy` semantic hash; the hot-history leaf tag `canwu.decision.hot-history-leaf.v2`; the decision ingress commitment `canwu.decision.ingress-request.v1`; the decision archive bucket page format (1) | — | — | unchanged: ticket biases are not part of the policy hash, and the two tags hash the canonical encoding of what they cover, so a biased ticket already hashes apart from an unbiased one |
| `MovementState` (runtime record payload) | — | — | shape unchanged; `validate` refuses an execution that keeps a closed booking, a binding's `replaces` naming a kept booking or named by two kept bindings, and more than 64 kept bookings in an execution or 16,384 in the runtime |
| `MovementBookingBindingV1::replaces` | names an earlier booking of its leg still in the runtime | names a booking that has left the runtime | — |
| `MovementState::retired_consumption` | the consumption of retired executions' bookings | the consumption of every booking that has left the runtime | — |
| `TransportExecution::bookings` (in the runtime) | every booking of the execution's life | the kept bookings, in request order | — |
| `MovementReportDetailV1::bookings` (report payload) | every booking of the execution | the kept bookings | payload shape and the `movement_report` schema hash (`33d6f3ab…ed28`) unchanged |
| `MovementLimitsV1` (not persisted) | `bookings_per_execution` 16 | `bookings_per_execution` 64, `bookings_per_runtime` 16,384 | the per-execution bound counts what is kept, not what was booked over the execution's life; the new field is the runtime-wide bound |
| `MOVEMENT_SEMANTIC_HASH` | `b211c92a…abbc` | `e01d702b…826f` | BLAKE3 of the string recorded in the proposal; the snapshot, continuation, and journal formats are unchanged |
| `sealed_evidence_cursor` (a derived read; nothing persisted) | the end of the last seal, or the settled cut of the continuation checkpoint the run was restored from | the end of the run's own last seal; `None` until a run seals after it is created or restored | derived from the segment manifest and the archived cursor the runtime already holds; no fiscal, snapshot, checkpoint, record, or plugin format changes |
| `canwu-military` payloads (`SCHEMA_VERSION`) | 1 | 2 | the engagement record changed shape; the plugin keeps one schema version for all its payloads, so no 0.20.0 military record loads |
| `canwu.military:engagement` | — | `max_minutes: u32` | activation refuses an active engagement whose `max_minutes` is 0 or above its kind rule's, or whose kind has no rule |
| `canwu.military:siege`, `canwu.military:crossing` | — | — | shapes unchanged; activation also checks the side lists and the crossing's defenders against `forces_per_side`, since commands now grow them |
| `canwu.military:registry` | — | — | shape unchanged; the report queue holds items only for subjects with a holder |
| `MilitaryCommandV1` (the `military_command_v1` and `military_apply_v1` payloads in the journals) | 17 variants | 18 variants | adds `JoinSiege { siege, expected_host_revision, side, forces }`; `OpenEngagementV1` gains `max_minutes`, `ReviseSiegeV1` gains `release`, `ReviseCrossing` gains `defenders` |
| `canwu-military` ingress | the command action `military_command_v1`; internal `military_apply_v1` and `military_step_v1` | the same, and the public ingress `military_timed_step_v1` (class `ScheduledSystem`, payload `Null`) | an ordinary host ingress record: the snapshot, the journals, the replay journal, and a continuation checkpoint's pinned ingress carry it while it is pending, and exact replay re-queues it |
| `canwu-military` plugin descriptor | version `0.20.0` | version `0.21.0`; semantic hash BLAKE3 of `canwu-military plugin semantic hash 0.21.0: engagements <resolver name>@<resolver version>` | the public ingress and the wake system's `core_ingress` read are descriptor-recorded; the `engagement_report` and `engagement_outcome` knowledge schemas are unchanged (v1, same bodies and hashes) |

Semantic identities that differ from 0.20.0: `canwu-movement`,
`canwu-military`, and the unpublished `canwu-force-supply-reference`. The other first-party plugins keep their semantic hash
constants; `canwu-transport`'s semantic version, the `movement_report` schema
hash, and every `GuardedUtilityPolicy` hash are unchanged. As with any
version change, the engine version in every checkpoint hash changes and
first-party plugins that take their plugin version from the crate version
report a new one.

New and changed public contracts, by crate:

- `canwu-decision`: `DecisionOption::bias` (new field; a struct literal that
  lists every field sets it, one built with `..DecisionOption::new(..)` needs
  nothing) and `DecisionOption::with_bias` (new builder);
  `DECISION_ARCHIVE_FORMAT_VERSION` is 2; the rustdoc of
  `WeightedUtilityEvaluator`, `with_option_bias`, `GuardedUtilityPolicy`, and
  `DecisionOptionEvaluation::bias` states the sum. Behaviour:
  `WeightedUtilityEvaluator::evaluate` adds the option's bias to its own for
  the option (checked `i64`; an overflow of the sum or of the score is
  `DecisionErrorCode::InvalidDecision` to the caller, as a factor overflow
  is, returned by `prepare_decision` and `drive_decision` before any ingress
  is queued); blocked and guard-excluded options are not scored and record no
  bias. No refusal is new: `Open` and `ReplaceOptions` admit any bias, and a
  `ReplaceOptions` that changes a bias advances the ticket version, so a
  response computed before it is stale.
- `canwu-sim`: `COMMITMENT_FORMAT_VERSION` is 8.
  `Simulation::sealed_evidence_cursor` and
  `CompactedSimulation::sealed_evidence_cursor` keep their signatures and
  answer as above; the rustdoc of `continuation_base` and
  `journal_segment_since` says that a continuation-restored run's retained
  evidence begins at its base until it seals.
- `canwu-api`: no new item (`DecisionOption`, both decision constants, and
  `sealed_evidence_cursor` on `Canwu`, `CompactedCanwu`, and `CanwuRun` were
  already there); no `&mut self` method on `Canwu` is added, so `gated!` is
  unchanged.
- `canwu-movement`: `MovementLimitsV1::bookings_per_runtime` (new field),
  `MovementLimitsV1::CURRENT.bookings_per_execution` 64,
  `MOVEMENT_SEMANTIC_HASH` (new value); the rustdoc of
  `bookings_per_execution`, `MovementBookingRequestV1::replaces`,
  `MovementBookingBindingV1::replaces`, `MovementState::retired_consumption`,
  `MovementState::validate`, and `MovementReportDetailV1::bookings` states
  the new meaning. Behaviour: closed and replaced bookings leave the
  execution, and departure reads every kept booking of its leg (the 0.20.0
  skip of replaced bookings is gone). Refusals of `RequestBooking`, each a
  recorded rejection, in order: a bounded tie-break key and a known pool with
  the booking's resource (`InvalidOperation`, `NotFound`); an identity
  neither kept nor named by a kept binding's `replaces` (`Conflict`); a known
  execution that is not arrival-pending (`NotFound`, `InvalidState`), an
  unstarted leg of the active revision (`InvalidState`), and a window inside
  the leg's re-timed planned window (`InvalidOperation`, `LimitExceeded`); a
  `replaces` naming a kept booking of the same execution and leg
  (`InvalidOperation`), not one that left because a kept booking of that leg
  replaced it (`Conflict`, "already replaced"), in a status that can be
  replaced (`InvalidState`); fewer than 64 kept bookings in the execution and
  16,384 in the runtime (`LimitExceeded`; 0.20.0 refused the 17th booking of
  the execution's life with `InvalidState`). No `canwu-transport`,
  `canwu-api`, or `canwu-sim` change.
- `canwu-fiscal`: no code change; the rustdoc of `prepare_fiscal_archive`
  and `FiscalArchiveError::UnsealedCitations` and the crate README say what
  the read says. `UnsealedCitations` keeps its shape and meaning on a run
  that has sealed, a continuation-restored run no longer meets it until it
  seals, and `Backpressure`, `NothingToArchive`, and `Mismatch` are unchanged.
- `canwu-military`: `MilitaryCommandV1::JoinSiege` (new
  variant), `timed_step_ingress(due_at) -> PluginIngressRequest` and
  `MILITARY_TIMED_STEP_INGRESS` (new), `OpenEngagementV1::max_minutes:
  Option<u32>`, `EngagementStateV1::max_minutes: u32`,
  `ReviseSiegeV1::release: Vec<ForceId>`, and
  `MilitaryCommandV1::ReviseCrossing::defenders: Option<Vec<ForceId>>` (new
  fields), `SCHEMA_VERSION` 2. Behaviour: a subject whose sides name no
  holder queues no report; the wake system skips a boundary that admitted a
  step packet of either kind; `JoinSiege` enters the siege's assault or
  sortie in progress; `InvestSite` refuses besiegers and defenders of one
  owner. Recorded rejections (`canwu.military.command_rejected.v1`), added to
  0.20.0's: a `max_minutes` of 0 or above the kind rule's
  (`ValueOutOfRange`); a joining force that is not free at the site, already
  in the siege, of another owner than its side or of the opposite side's
  owner, or past the siege's or its open fight's side limit, or a join of a
  force the issuer does not control (`InvalidAuthority`); an `InvestSite`
  whose besiegers and defenders have one owner; a release of a force not in
  the siege, in a fight, or not the issuer's (`InvalidAuthority`), or a
  release that would leave no besieger; a revised defender not at the far
  bank, the crossing force itself, or past the side limit, or a revision by
  an issuer who controls neither the crossing force nor a defender, or who
  would remove a defender it does not control (`InvalidAuthority`). A force named twice
  in a join, a release, or a revised defender list is refused at admission
  (`InvalidPayload`). The timed step cannot be refused in a boundary: a
  non-null payload is refused when the host enqueues it, and a timed step
  with no rulebook installed or no work due steps nothing. `canwu-api` and
  the reference crates are unchanged in behaviour (the starter and the
  content only build the new fields).

The source-incompatible changes are the new fields (`DecisionOption::bias`,
`MovementLimitsV1::bookings_per_runtime`, `OpenEngagementV1::max_minutes`,
`EngagementStateV1::max_minutes`, `ReviseSiegeV1::release`, and
`MilitaryCommandV1::ReviseCrossing::defenders`) and the new variant
`MilitaryCommandV1::JoinSiege`. No `&mut self` method on `Canwu` is added.
The release is therefore a minor version.

Version 0.21.0 also changes these behaviours, which are visible to existing
code and runs:

- **A ticket's options carry a bias.** The trace's `bias` is the policy's
  bias for the option plus the bias of the option on the ticket version the
  trace names; a host whose tickets carry no bias scores exactly as in
  0.20.0. A ticket bias that cancels the policy's records zero and is
  omitted. A host that evaluates a policy again after a restore scores the
  same, because the bias is in the ticket it reads.
- **Closed bookings are not in the live runtime.**
  `TransportExecution::bookings` and the owner's report list only the kept
  bookings, so a booking's final status after it closed is read from a
  report published while it was kept or from the record history; a replaced
  booking is gone from the runtime when its replacement is admitted, and a
  settled or cancelled execution keeps no booking. A pool's `consumed` is its
  kept consumed bookings plus `retired_consumption`, which gains a booking's
  quantity when the booking leaves, not only when its execution retires.
- **The booking bound counts what is kept.** A leg may book more than 16 lots
  at once (up to 64 kept per execution, the lots the leg under way consumed
  and the lost lots not yet replaced counted), and a lost lot is re-booked in
  place with `replaces` as often as it is lost, because the replacement takes
  its original's place. `LimitExceeded` on `RequestBooking` means that the
  execution or the runtime keeps as many bookings as it may.
- **A continuation-restored run archives freely until it seals.** A host
  that saves only by continuation checkpoint and never seals archives every
  closed book in every session again, and its ledgers no longer fill after a
  restore. When such a run seals, its segments start at its base, and from
  then on citations past its own last seal are refused as before. Forks
  answer as their source does; a continuation checkpoint written by a run
  that archived books citing versions after its base no longer carries those
  versions and restores.
- **Military.** A host without report holders writes the
  registry once in a stepping boundary when its own fields move and not at
  all otherwise; a host with holders behaves as in 0.20.0. A fight's duration
  is fixed when it opens. A joined or released force changes the siege's
  investment from its next siege day that runs (in the same boundary when one
  is due there); a force that joins during the siege's assault or sortie
  enters that fight too, while revised crossing defenders enter only the next
  landed wave's bridgehead fight. Every command the timed step's boundary
  admits, queued as ingress for its instant or proposed during it, applies in
  the next cut, after the step.

Upgrading from 0.20.0, for hosts and plugin authors:

- **Pin `=0.21.0`** for `canwu-api` and every extension. Nothing earlier
  loads.
- **A decision host** that registered a controller per bias value (a
  per-ticket value folded into `with_option_bias`) registers one controller
  per decision maker and class with the policy's standing biases only, and
  writes each ticket's value on its option with `DecisionOption::with_bias`
  when it drafts the ticket or replaces its options; the trace's `bias` is
  then the sum of the two. Struct literals of `DecisionOption` that list
  every field add `bias: 0`. Decision archive blobs written by 0.20.0
  (format 1) are refused, so keep them with the 0.20.0 engine.
- **A movement host** may book more than 16 lots for one leg and re-book a
  lost lot in place every time it is lost; a leg no longer has to wait for
  lots it cannot book again. A host that read a booking's final status from
  the runtime after it closed reads it from a report published while the
  booking was kept or from the record history, or records it when it closes
  the booking. Treat `LimitExceeded` on `RequestBooking` as the bound (0.20.0
  answered the 17th booking of a life with `InvalidState`). A hand-built
  runtime (`MovementState::into_initial_record`) keeps no closed booking, and
  a binding's `replaces` names a booking not in the runtime; struct literals
  of `MovementLimitsV1` add `bookings_per_runtime` (a host reads `CURRENT`).
- **A fiscal host** that saves only by continuation checkpoint archives its
  closed books in every session again; a "not yet" arm for
  `UnsealedCitations` may stay, it no longer fires there. A host that read
  `sealed_evidence_cursor()` for where a run's retained evidence begins gets
  the 0.20.0 answer with
  `run.sealed_evidence_cursor().or_else(|| run.continuation_base().map(|base| base.cut))`
  on a `CompactedCanwu` (`continuation_base` joined `CanwuRun` in 0.33.0; a base at
  the zero cut answers `Some` of it where 0.20.0 answered `None`);
  `continuation_base()` alone is not that answer, since it stays set after
  the run's first seal. A sealing host changes nothing.
- **A military host** adds `max_minutes: None` to
  `OpenEngagementV1` literals (the kind's duration, as before), `release:
  Vec::new()` to `ReviseSiegeV1`, and `defenders: None` to
  `MilitaryCommandV1::ReviseCrossing`; payloads use `SCHEMA_VERSION` (now 2),
  so a host that writes the constant needs no other change. A host that names
  no report holder pays at most one registry write a stepping boundary, with
  no change on its side. To open a fight shorter than its kind, set
  `max_minutes`. To add a column to an invested place, send `JoinSiege` (not
  a second `InvestSite`); during the siege's assault or sortie the column
  also enters that fight, and an `InvestSite` whose besiegers and defenders
  have one owner is refused. To let a
  besieged force march off, release it with `ReviseSiege { release }` and
  place it in the same admission order; lift a siege whose last besieger
  leaves with `LiftSiege`. To make a force that reached the far bank resist
  the landing, send `ReviseCrossing { defenders: Some(..) }`. To step once a
  day without a boundary of the step's own, queue
  `timed_step_ingress(<the next daily boundary's time>)` on the run handle
  after each daily boundary instead of sending `Step`; the default wake
  cadence may stay. Commands that boundary admits apply in later cuts after
  the step; on a day whose orders must apply before the step, send `Step`
  with them and withdraw that day's timed step with `cancel_plugin_ingress`.
  No 0.20.0 save loads (every military record carries schema version 1), and
  a host record that embeds a 0.20.0 `ReviseSiege` does not decode (`release`
  is required); an embedded `OpenEngagement` or `ReviseCrossing` decodes with
  `max_minutes` or `defenders` as `None`.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.21.0; nothing from 0.20.0 loads.
- **Force-supply reference.** A host that runs the unpublished
  `canwu-force-supply-reference` rebuilds its initial force root with
  `into_initial_record`; a format-2 root is refused.

Known limits carried by this release, each stated in its proposal:

- Decisions: a trace records one bias per option, and its ticket part is the
  bias of the option on the ticket version the trace names (always the
  current options for a resolving trace, but not for a deferring trace after
  a later `ReplaceOptions`, because hot history keeps only a ticket's latest
  version); only the shipped utility evaluator reads the bias (rule, human,
  external, and LLM policies ignore it, `ExternalDecisionRequest` does not
  carry it, and a host `UtilityEvaluator` reads `option.bias` only if it
  chooses to); a policy built on `WeightedUtilityEvaluator` cannot opt out of
  ticket biases; the bias is unbounded, so a host that wants a clamp applies
  it when it drafts the option
  ([known limits](proposals/decision-ticket-option-bias.md#known-limits)).
- Movement: closed bookings are not in the live runtime (a booking that
  closes in the boundary it was decided appears in no report); a replaced
  booking's identity is free again once its replacement leaves, so a host
  that wants booking identities unique for the run keeps them so; the bound
  counts the leg under way, so a host that books the next leg while the
  current one is under way needs room for both (two legs of 32 lots), and a
  lost lot counts until it is replaced or its leg fails; one runtime-wide
  booking bound without a per-owner quota; each `RequestBooking` scans every
  kept binding of the runtime (at most 16,384) for a `replaces` naming its
  identity; an `OfferPool` window can be narrowed past a consumed booking
  that left, the pool's `consumed` still holding the quantity; a report of an
  execution near 64 kept bookings and 64 legs with labels near 256 bytes can
  pass the 64 KiB knowledge payload limit and is withheld with
  `canwu.movement.report_withheld.v1`
  ([known limits](proposals/movement-kept-bookings.md#known-limits)). The
  0.20.0 limit that replacements count against `bookings_per_execution` (16)
  is lifted.
- Fiscal: a host that saves only by continuation checkpoint and never seals
  keeps no segment, so the versions its archived books cite are in nothing
  it holds once their books leave the run (the archived book names them by
  identity), as was already true for every citation at or below a restore's
  base and for a never-sealed run's first session; a host that seals at each
  save archives, in its first session after a continuation restore and until
  its first seal there, books whose citations its next seal puts in a segment
  rather than one that already holds them, as in a fresh run's first session
  (seal at each save, before the continuation checkpoint, keeps every
  archived citation in a segment); a "not yet" arm for `UnsealedCitations`
  is harmless
  ([known limits](proposals/fiscal-archive-after-continuation-restore.md#known-limits)).
- Military: a day's orders still cost their boundaries
  (a command admitted by the timed step's boundary, queued as ingress for its
  instant or proposed during it, applies in the next cut, after the step, so
  a host whose orders depend on its daily boundary's
  results still pays the command boundary and the cut that applies them, and
  those orders step from the next timed step, a day after a `Step` sent with
  them would); report holders are fixed at the opening, so a fight, siege, or
  crossing opened without them never queues a report; joined and released
  forces change the siege from its next siege day (investment is not
  recomputed at once), and a besieger that joins during a relief stands
  beside it, not in it; a fight's duration is fixed at its opening and a
  fight the plugin opens takes its kind's; revised crossing defenders do not
  enter a fight already in progress; the 0.20.0 military limits (engine
  finding E-51) stand
  ([known limits](proposals/military-engagement-revisions.md#known-limits)).
- Every limit of the 0.20.0 entry stands except the booking bound of 16 for
  an execution's life (downstream gap G-83) and the continuation restore
  counted as a seal (downstream gap G-91), which this release fixes.

The hash algorithms are unchanged. The engine version in every checkpoint
hash changes, first-party plugins that take their plugin version from the
crate version report a new one, and the exact engine-version check rejects
0.20.0 saves; retain the 0.20.0 engine to read them.

Version 0.20.0 is a pre-1.0 minor release. Its changes come from the
packages that close every downstream gap and engine finding filed against
0.19.0, each with its own proposal:

- [correspondence domain-entity parties, withheld reports, and refused seeds](proposals/correspondence-domain-parties.md)
  (`canwu-correspondence`: downstream gaps G-72 and G-78, and the
  correspondence half of engine finding E-41);
- [movement holds before departure, re-timed later legs, and booking revocation](proposals/movement-holds-and-revocation.md)
  (`canwu-movement`, `canwu-transport`: downstream gaps G-73, G-79, and
  G-80, engine finding E-48);
- [decision deadlines, reassignment, and reads](proposals/decision-deadlines-reassignment-and-reads.md)
  (`canwu-decision`, `canwu-sim`, `canwu-api`: downstream gaps G-70, G-81,
  and G-82);
- [military engagements](proposals/military-engagements.md)
  (`canwu-military`, `canwu-military-reference-content`,
  `canwu-military-reference`: downstream gap G-38; it supersedes
  [military domain design](proposals/military-domain-design.md));
- [resource continuation evidence and completion reports](proposals/resource-continuation-and-completion-reports.md)
  (`canwu-resource`, `canwu-production`, `canwu-technology`: downstream
  gaps G-74, G-75, G-76, and G-77);
- [calendar marks and keyed-draw retirement](proposals/calendar-marks-and-draw-retirement.md)
  (`canwu-sim`, `canwu-api`: downstream gaps G-69 and G-71).

What changed, in one list:

- **Correspondence parties.** `canwu-correspondence` names a domain-entity
  sender, recipient, carrier, opportunity candidate, interceptor, or seed
  holder by its domain record, in its operation, opportunity, and seed
  records and in the delivery-attempt and access bindings it hands to
  `canwu-information`; the prepared dispatch's sender is matched in either
  form. Its party roles admit a retired entity, so a correspondence record
  never stops a party's owner from retiring it. A carrier the engine refuses
  as a knowledge holder (retired, deleted, dead, or ineligible) takes no new
  correspondence, retry, or delegation: `InvalidAuthority` at admission, and
  a start whose carrier became so before it settled is skipped with
  `canwu.correspondence.start_skipped.v1` (a retry is recorded without an
  attempt).
- **Withheld reports and refused seeds.** An attempt report to a carrier the
  engine refuses is withheld with
  `canwu.correspondence.attempt_report_withheld.v1`. A knowledge seed whose
  holder the engine refuses, that one publication directive cannot carry, or
  that states a connection no planning network admits publishes nothing and
  records a **seed refusal** (`KnowledgeSeedRefusal`: `HolderUnavailable`,
  `TooLarge`, or `InvalidConnection`) on its `KnowledgeSeedReceipt`, whose
  `published_at` is now `settled_at`. Each of these was a failed boundary.
  The plugin semantic hash changes.
- **Holds before departure and re-timed later legs.**
  `MovementOperation::DelayLeg { execution, leg, until, reason,
  retime_later_legs }` holds the current leg whether it has departed (its
  arrival, as in 0.19.0) or not (its departure, bounded by the departure
  that was pending when the leg was first held), without an itinerary
  revision. `MovementLegHoldV1` is reshaped (`kind`, `scheduled_at`,
  `retime_later_legs`). With `retime_later_legs`, the part of the hold that
  elapsed is added to the order's **schedule shift**
  (`MovementOrderRecordV1::schedule_shift`), which moves the planned
  departures and booking windows of the later legs so they keep their
  planned spacing; a reroute resets it.
- **Booking revocation and replacement.** A pool's custodian, or an
  application incident, revokes a confirmed booking with
  `MovementOperation::RevokeBooking { pool, booking, reason }`
  (`canwu-transport`: `CapacityBookingStatus::Revoked`,
  `CapacityBooking::revoke`, `CapacityBookingRevocationV1`); the capacity
  returns to the pool. The owner replaces a lost booking with a new request
  that names it (`MovementBookingRequestV1::replaces`), and a replaced
  booking no longer counts at departure.
- **Superseded dues are withdrawn.** When an operation or a hold replaces a
  leg due that is not yet due, the movement plugin withdraws the queued
  `movement_leg_due_v1` packet with `CancelPluginIngress`, so superseded
  packets neither accumulate nor wake a boundary (E-48).
  `TRANSPORT_SEMANTIC_VERSION` is `canwu-transport.v6`; the movement
  semantic hash and the `movement_report` schema hash change.
- **Option bias.** `WeightedUtilityEvaluator::with_option_bias(option_id,
  bias)` adds a policy's standing integer preference for one option to its
  weighted score, recorded apart from the factor lines as
  `DecisionOptionEvaluation::bias`; a `GuardedUtilityPolicy` that declares a
  bias has a new semantic hash, one without keeps its 0.19.0 hash.
- **Deadline extension and reassignment.**
  `DecisionMutation::ExtendDeadline { ticket_id, expected_version, deadline }`
  moves an open ticket's deadline later under the same ticket ID;
  `DecisionMutation::Reassign { ticket_id, expected_version, controller_id }`
  moves an open ticket to another registered controller, which alone may then
  resolve it; the decision maker and lineage stay. Both are checked at
  admission against the ticket version, advance it, and are journalled like
  every non-resolving mutation; every refusal is a recorded rejection.
- **Ticket reads and the admission batch.**
  `SimulationView::decision_tickets_opened` (the tickets the current
  boundary's admitted `Open`s created, in admission order),
  `open_decision_tickets_of(&EntityRef)`, and
  `open_decision_tickets_of_controller(&str)`, behind the
  `canwu.core.decisions` read, with the same three on `Simulation`,
  `CompactedSimulation`, `Canwu`, and `CompactedCanwu` for the trusted host.
  The **admission batch** is persisted decision state committed in
  `canwu.commitment.decisions.v3`; `COMMITMENT_FORMAT_VERSION` became 7
  (0.21.0 moves it to 8).
- **The engagement engine.** `canwu-military` is rewritten as an engagement
  engine: typed forces in the host's world, stepped engagements on a
  host-installed `CombatRulebookV1` and a `StepResolver`
  (`ParametricStepResolver` or the host's own type), sieges and contested
  crossings, holder-relative `engagement_report` and `engagement_outcome`
  knowledge, and an optional outcome signal; it owns no doctrine, catalogue,
  control, or store. `canwu-military-reference-content` becomes the
  synthetic rulebook (`synthetic_rulebook_v1`) and `canwu-military-reference`
  the engagement starter (`demo_engagement_scenario`, example
  `military_starter`).
- **Resource continuation evidence.** Each hot terminal bucket declares the
  exact evidence of its records identity-only, and the live root the
  versions its held completion state and observation heads cite
  (`canwu_identity_evidence_dependencies`), so a seal or a continuation
  checkpoint taken while a completion lease's outcomes are hot keeps proof of
  every version they cite, and the run restores, validates, and continues
  exactly (G-77). The production root declares the pending output source of
  every execution that has no output outcomes yet.
  `RESOURCE_STATE_FORMAT_VERSION` 6, `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION`
  2, and `RESOURCE_LIVE_BUCKET_FORMAT_VERSION` 2.
- **Completion reports given up.** A completion's reserved holder report
  whose grant has no observation head, or whose holder the engine refuses,
  is given up when it falls due: the participant archives without it and no
  report wake is queued (G-75). A completion operation that reserves reports
  for a holder the engine refuses is a recorded `invalid_authority`
  rejection, `install_report_grant` refuses a holder kind that can hold no
  knowledge, and a `RecordObservation` head's sources must be current.
- **Declared technology reads and domain-entity technology references.**
  Production declares the `AssetBinding` and `ApplicationSpec` reads and
  refuses a cited record of the wrong kind before reading it (G-74);
  `TechnologyRecordPayload::references` names a domain-entity holder,
  operator, owner, adopter, sponsor, authorizer (`authorized_by`), observer,
  asserter (`asserted_by`), assessor, or site as its domain record (G-76).
  The resource, production, and technology semantic hashes change.
- **Calendar marks.** A host that runs more than one
  calendar marks a calendar boundary with the calendars whose period starts
  there: `schedule_calendar_marks(due_at, marks)` with
  `CalendarMark { cadence, calendar }`. A boundary system registered with a
  calendar key (`BoundarySystemContract::calendar`) is due only in a boundary
  that carries its own mark of its cadence; a system without a key is due in
  every boundary of its cadence, as before. `SimulationView::calendar_marks`
  reads the marks of the boundary being settled, and `BoundaryRecord` and
  `BoundarySummary` carry them. A calendar key is non-empty, free of surrounding whitespace,
  at most `MAX_CALENDAR_KEY_BYTES` (64) bytes, and has no control characters;
  marks on a boundary with no admitted calendar ingress are refused. The core
  still keeps no calendar.
- **Keyed-draw retirement.** A boundary system may
  declare, for a stream it owns, how long its operation-keyed draws stay in
  the keyed-draw ledger (`BoundarySystemContract::keyed_draw_retirement`,
  `KeyedDrawRetirement { stream, after }`). The first boundary at or after a
  draw's boundary time plus `after` drops it before any system runs; a later
  request with the same address draws afresh under a new draw ID (the same
  value for the same bound and purpose) and is no longer checked against the
  retired draw. Draw records stay as evidence. Every restore and exact replay
  retire alike, and a continuation checkpoint carries only the draws not
  retired at its time and refuses one that lists a retired draw:
  `CONTINUATION_CHECKPOINT_FORMAT_VERSION` 4.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.20.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.20.0"` and the
same version of every extension. Nothing written by 0.19.0 is read by
0.20.0. There is no migration and no decoding of an old shape: the exact
engine-version check refuses every 0.19.0 snapshot, checkpoint journal, paged
checkpoint, continuation checkpoint, replay journal, evidence segment, and
scenario that records its engine version; a commitment at format 6 and a
continuation checkpoint at format 3 are refused by their format as well; a
run with the correspondence, movement, resource, production, technology, or
military plugin would also be refused by its semantic hash, and a resource
root by its state format 6 and bucket formats 2. A scenario built with
0.19.0 types is rebuilt with the 0.20.0 types: a `DelayLeg` carries
`retime_later_legs`, a `KnowledgeSeedReceipt` has `settled_at` and
`refusal`, a resource root installed with `ResourceState::into_records`
encodes at state format 6 with bucket format 2 and its identity-only
declaration, and no 0.19.0 military record loads. Retain the 0.19.0 engine
to read 0.19.0 data.

Formats and schemas that change, each deliberately versioned:

| Item | 0.19.0 | 0.20.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation-checkpoint formats | 9, 6, 6, 7, 3 | 9, 7, 6, 7, 4 | commitment 7 commits to decision state through `canwu.commitment.decisions.v3` (the admission batch); continuation checkpoint 4 lists in `keyed_draws` only the draws not retired at `now` and a restore refuses one that lists a retired draw; the other three keep their shape; the engine version in every checkpoint hash changes |
| Decision commitment | `canwu.commitment.decisions.v2` | `canwu.commitment.decisions.v3` | over the controllers, the hot-history root, the archive receipt root, and the admission batch; every checkpoint hash and `v1:` state commitment of a run with decision state differs |
| `DecisionState` (snapshot, compact and paged checkpoint hot state, continuation checkpoint) | — | — | `opened_in_batch: [DecisionTicketId]`, omitted while empty; the open-ticket indexes by decision maker and by controller are derived and not encoded |
| `DecisionMutation` (decision ingress, replay journal) | 5 variants | 7 variants | adds `extend_deadline { ticket_id, expected_version, deadline }` and `reassign { ticket_id, expected_version, controller_id }` |
| `DecisionOptionEvaluation` (in `PolicyDecision` and `DecisionTrace`, hot history and archive blobs) | — | — | `bias: i64`, omitted when zero; decision archive blob format stays 1 |
| `WeightedUtilityEvaluator` | — | — | `option_biases`, omitted while empty |
| `GuardedUtilityPolicy` semantic hash | — | — | unchanged without biases; a tagged, length-prefixed option-bias section is appended when any is declared, so such a policy is refused by a binding of the same ID and version (`PolicyMismatch`) |
| `DecisionState::validate` | deadline index | every open-ticket index and the batch | also refuses an inconsistent decision-maker or controller index and a batch that repeats a ticket or names one outside hot history; snapshot validation reconstructs the batch per boundary from admitted ingress |
| `IngressPayload::Calendar` (snapshot, journals, replay journal, pinned continuation ingress) | `cadences` | `cadences`, `calendar_marks` | `calendar_marks: Vec<CalendarMark>`, omitted while empty; canonical (sorted, unique, each mark's cadence among `cadences`), checked at load |
| `BoundaryRecord` and its hash material `canwu.boundary-record.v1` | — | — | `calendar_marks`, omitted while empty, so an unmarked run hashes as before; must equal the admitted calendar ingress's marks |
| `BoundarySummary` (boundary ledger, continuation `settled_boundaries`) | — | — | `calendar_marks`, omitted while empty |
| Plugin descriptor `BoundarySystemContract` | — | — | `calendar: Option<String>` (omitted while `None`) and `keyed_draw_retirement: Vec<KeyedDrawRetirement>` (omitted while empty, sorted by stream, each stream once with a positive duration); both part of the descriptor and so of the run's identity; a key on an `EventDriven` system, a malformed key, or a retirement naming an undeclared stream is `InvalidPluginRegistration` and `InvalidSnapshot` at load |
| `MovementOperation` (command and incident payloads) | 11 variants | 12 variants | `delay_leg` adds the required `retime_later_legs`; adds `revoke_booking { pool, booking, reason }`; the incident allow-list gains `RevokeBooking` |
| `MovementLegHoldV1` (in `MovementOrderRecordV1::hold` and `MovementReportDetailV1::hold`) | `leg, scheduled_arrival_at, until, reason, held_at` | `leg, kind, scheduled_at, until, reason, held_at, retime_later_legs` | `kind` is `Departure` or `Arrival`; `scheduled_at` is the due the hold replaced (a departed leg's departure plus its planned duration, or the departure pending when the leg was first held) |
| `MovementOrderRecordV1` (runtime) | — | — | `schedule_shift`, omitted when zero |
| `MovementBookingRequestV1` (command payload) and `MovementBookingBindingV1` (runtime) | — | — | `replaces: Option<CapacityBookingId>`, omitted when `None` |
| `CapacityBooking` (`canwu-transport`, in the movement runtime and reports) | — | — | `revocation: Option<CapacityBookingRevocationV1>` (`at`, `reason`), omitted when `None`, present exactly when the status is `revoked` |
| `CapacityBookingStatus` | 7 values | 8 values | adds `revoked`; `Confirmed → Revoked` returns the quantity from the pool's `booked` |
| `MovementReportDetailV1` (report payload) | — | — | `schedule_shift`, omitted when zero; `hold` carries the reshaped `MovementLegHoldV1` |
| `MovementState::validate` | a booking window inside its leg's planned window; a hold on a departed leg only | a booking window starts no earlier than the leg's planned departure and lasts no longer than the leg; a hold of either kind; replacement and revocation invariants; a non-negative, bounded shift | applied at activation, at each load of the runtime, and to every candidate |
| `TRANSPORT_SEMANTIC_VERSION` | `canwu-transport.v5` | `canwu-transport.v6` | the revocation transition and status |
| `MOVEMENT_SEMANTIC_HASH` | `6cf78f1f…550e` | `b211c92a…abbc` | BLAKE3 of the string recorded in the proposal |
| `movement_report` knowledge schema hash | `81cf8978…4f11` | `33d6f3ab…ed28` | BLAKE3 of the string recorded in the proposal; the schema id stays at version 1 |
| `movement_incident_v1` descriptor description | "…delay, reroute, or handoff" | "…delay, reroute, handoff, or booking revocation" | part of the plugin descriptor |
| `KnowledgeSeedReceipt` (record `canwu.correspondence.knowledge_seed`) | `seed_key`, `canonical_input_hash`, `holder`, `published_at` | `seed_key`, `canonical_input_hash`, `holder`, `settled_at`, `refusal` | `published_at` renamed `settled_at` (the boundary time the seed settled, published or refused); `refusal: Option<KnowledgeSeedRefusal>`, omitted when `None`; `holder` is referenced only when the holder accepts knowledge |
| `KnowledgeSeedRefusal` | — | new | internally tagged (`type`: `holder_unavailable`; `too_large` with `records` and `largest_record_bytes`; `invalid_connection` with `connection` and `reason`), unknown fields refused |
| Correspondence party references and record schemas | `Core` targets; party roles `allow_retired: false`; seed `holder` required | a domain-entity party is a `Domain` target; the party roles of the operation, opportunity, and seed receipt `allow_retired: true`; the seed receipt's `holder` reference role is optional in the schema | 0.19.0 could write no domain target, so no 0.19.0 run held one |
| `correspondence-lifecycle-v1` contract | no `emits` | `emits: ["canwu.correspondence.start_skipped.v1"]` | part of the plugin descriptor |
| `correspondence-knowledge-ingress-v1` contract | no `emits` | `emits: ["canwu.correspondence.attempt_report_withheld.v1"]` | part of the plugin descriptor |
| `canwu-correspondence` semantic hash | `a197a514…5685` | `c26226b9…cfcf` | BLAKE3 of the string recorded in the proposal; the knowledge schema hashes are unchanged |
| `RESOURCE_STATE_FORMAT_VERSION` | 5 | 6 | the live root gains `canwu_identity_evidence_dependencies` (`IdentityEvidenceDependenciesV1`: sorted, unique, no initial-scenario version), the versions its completion lease grants lock, each held, prepared, consumed, or report-waiting external participant's coordinator source and locked external versions, and the source versions of every observation head; counted in `max_state_bytes`; validation refuses a live root whose declaration differs from `computed_identity_evidence`, and a report grant whose holder kind can hold no knowledge |
| `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION` | 1 | 2 | a bucket has `format_version`, `bucket`, `entries`, and `canwu_identity_evidence_dependencies`, the union of its entries' exact evidence (`ResourceTerminalArchivePayloadV1::exact_evidence`); a whole-root read and `ResourceState::from_records` refuse a bucket whose declaration is not the one its entries make; a partial read checks the field's shape and rewrites the declaration whenever it writes the bucket |
| `RESOURCE_LIVE_BUCKET_FORMAT_VERSION` | 1 | 2 | the same field, always empty; any read refuses a live bucket that declares evidence |
| Resource record schemas | `runtime` declares the payload-required continuation | `runtime` declares both reserved properties; `bucket` declares the identity-only one, required on both bucket families | — |
| Production runtime record (`canwu.production:runtime`, scope roots) | — | — | the payload gains `canwu_identity_evidence_dependencies`, the pending output sources of executions without output outcomes yet; its schema declares the property; the canonical-encoding check of restore and activation covers it; the production state formats are otherwise unchanged |
| Resource archive | blob format 1 | blob format 1 | an archived entry carries the same `exact_evidence` as before, now built from `ResourceTerminalArchivePayloadV1::exact_evidence` |
| `RESOURCE_SEMANTIC_HASH` | `3a1e04cb…32ac` | `6fbe0308…159a` | BLAKE3 of the string recorded in the proposal |
| `PRODUCTION_SEMANTIC_HASH` | `7b39f2f5…8ed0` | `eded5044…6d9e` | BLAKE3 of the string recorded in the proposal |
| `canwu-technology` plugin semantic hash | `63f9af9a…23ed` | `8b4703e2…ce3a` | BLAKE3 of the string recorded in the proposal; its record references name a domain entity as a `Domain` target |
| `canwu-military` record kinds | `catalog`, `force`, `operation`, `combat`, `occupation`, `knowledge`, `provider_outcome`, `ledger` | `rulebook` (create-only), `registry`, `force`, `engagement`, `engagement_steps`, `siege`, `crossing` (versioned), `engagement_summary` (create-only) | all schema version 1 of the new shapes; no 0.19.0 payload loads |
| `canwu-military` knowledge schemas | `canwu.military:military_report` v1, payload `Any` | `canwu.military:engagement_report` v1 (`RetireWhenSuperseded`) and `canwu.military:engagement_outcome` v1 (`Keep`) | typed `EngagementReportV1` payloads, new schema hashes |
| `canwu-military` random streams | `military-operation` | `crossing-interception`, `step-contingency` | each draw cites the admitted step packet |
| `canwu-military` ingress | the host command action `military_command_v1`; internal ingress for the command's settlement; the public acknowledgement ingress `military_provider_ack_v1` | the host command action `military_command_v1` (unchanged name, new payload `MilitaryCommandV1`); internal ingress `military_apply_v1` and `military_step_v1` | the acknowledgement ingress is removed; the internal packet types are new |
| `canwu-military` plugin descriptor | version `0.1.0`, semantic hash `f07c44f9…3810` | version `0.20.0`; semantic hash BLAKE3 of `canwu-military plugin semantic hash 0.20.0: engagements <resolver name>@<resolver version>` | a `String` held by the plugin, so a host resolver type gives the plugin its own identity; the wake cadence, the outcome-signal target, and the publication reservation are descriptor-recorded |
| `canwu-military` scenario records | a `MilitaryCatalog` record `root` | a `rulebook` record and `force` records (`record_from`), or by command | — |

Semantic identities that differ from 0.19.0: `canwu-correspondence`,
`canwu-movement` (with `canwu-transport`'s semantic version),
`canwu-resource`, `canwu-production`, `canwu-technology`, and
`canwu-military`. The other first-party plugins keep their semantic hash
constants, and a `GuardedUtilityPolicy` keeps its hash unless it declares an
option bias. As with any version change, the engine version in every
checkpoint hash changes and first-party plugins that take their plugin
version from the crate version report a new one.

New and changed public contracts, by crate:

- `canwu-correspondence`: `KnowledgeSeedRefusal` (new enum, re-exported from
  the crate root), `KnowledgeSeedReceipt::refusal` (new field), and
  `KnowledgeSeedReceipt::settled_at` (renamed from `published_at`);
  `ATTEMPT_REPORT_WITHHELD_EVENT` and `START_SKIPPED_EVENT` (new constants).
  Behaviour: domain-entity parties are admitted everywhere, the dispatch
  sender is matched in either form, a carrier the engine refuses as a
  knowledge holder is refused for a correspondence, a retry, or a
  delegation, and seeds and reports are refused as above. No `canwu-api` or
  `canwu-sim` change.
- `canwu-transport` (re-exported by `canwu-api`):
  `CapacityBookingStatus::Revoked`, `CapacityBookingRevocationV1` (new),
  `CapacityBooking::revocation` (new field), `CapacityBooking::revoke(at,
  reason)` (new method; `transition` refuses `Revoked`),
  `TRANSPORT_SEMANTIC_VERSION` (new value).
- `canwu-movement`: `MovementOperation::DelayLeg::retime_later_legs`,
  `MovementOperation::RevokeBooking` (new variant;
  `MovementOperation::execution` returns `None` for it, like `OfferPool`),
  `MovementBookingRequestV1::replaces`, `MovementBookingBindingV1::replaces`,
  `MovementOrderRecordV1::schedule_shift`,
  `MovementReportDetailV1::schedule_shift`, `MovementLegHoldV1` reshaped
  (`kind`, `scheduled_at`, `retime_later_legs`) with
  `MovementLegHoldV1::extension`, `MOVEMENT_SEMANTIC_HASH`. Behaviour:
  `DelayLeg` on a leg that has not departed is applied (it was an
  `InvalidState` rejection); a superseded due is withdrawn; the runtime
  validation of booking windows is relaxed as above. Refusals, each a
  recorded rejection: `DelayLeg` needs a known execution (`NotFound`) from
  its owner or operator (`Unauthorized`), a bounded reason
  (`InvalidOperation`), the current leg departed or `Planned`, `Booked`, or
  `Waiting` with a pending departure due (`InvalidState`), `until` no earlier
  than the boundary and the due it holds (`InvalidOperation`) and within
  `time_bound_minutes` (`LimitExceeded`), and a valid candidate runtime
  (`InvalidState`); `RevokeBooking` needs a known pool (`NotFound`), the
  pool's custodian or an incident (`Unauthorized`), a bounded reason
  (`InvalidOperation`), a booking bound to that pool (`NotFound`) and
  `Confirmed` (`InvalidState`); `RequestBooking` needs a window inside the
  leg's planned window moved by the booking shift (`InvalidOperation`, or
  `LimitExceeded` past the time bound) and a `replaces` that names a booking
  of the same execution and leg (`InvalidOperation`), not yet replaced
  (`Conflict`), and requested, confirmed, failed, expired, or revoked
  (`InvalidState`).
- `canwu-decision`: `DecisionMutation::ExtendDeadline` and
  `DecisionMutation::Reassign` (new variants);
  `DecisionOptionEvaluation::bias` (new field);
  `WeightedUtilityEvaluator::option_biases` and `with_option_bias`
  (zero removes the entry); `DecisionState::open_tickets_of_decision_maker`,
  `open_tickets_of_controller`, `begin_admission_batch`,
  `tickets_opened_in_batch`, and `ticket_ids_opened_in_batch`. Refusals,
  each a recorded rejection with an existing code: `ExtendDeadline` on a
  ticket that is not hot (`TicketNotFound`), not open or past its deadline
  (`ClosedTicket`), at another version (`VersionConflict`), without a
  deadline, or with a deadline not later than the current one
  (`InvalidDecision`); `Reassign` to a controller whose authority person is
  unavailable (`IssuerUnavailable`), to an unregistered controller or the
  one assigned (`InvalidController`), or breaking the lineage link to a hot
  parent (`InvalidDecision`); a `Resolve` from the old controller
  (`InvalidController`).
- `canwu-sim`: `SimulationView::decision_tickets_opened`,
  `open_decision_tickets_of`, and `open_decision_tickets_of_controller`
  (each behind a declared `StateKey::core_decisions()` read, otherwise
  `UndeclaredStateRead`), and the same three on `Simulation` and
  `CompactedSimulation`, where `decision_tickets_opened` lists the latest
  settled boundary's tickets. `CalendarMark` (with `new`),
  `MAX_CALENDAR_KEY_BYTES` (64), `KeyedDrawRetirement` (with `new`),
  `schedule_calendar_marks(due_at, marks)` on `Simulation` and
  `CompactedSimulation` (`InvalidBoundary` for an empty list, an
  `EventDriven` mark, or a non-canonical or over-long key, before anything
  is queued), `SimulationView::calendar_marks` (no read declaration; empty
  outside a boundary system), `BoundarySystemContract::calendar` and
  `keyed_draw_retirement` (`BoundarySystemContract::new` sets `None` and
  empty), `BoundaryRecord::calendar_marks`, `BoundarySummary::calendar_marks`,
  `IngressPayload::Calendar::calendar_marks`.
- `canwu-api`: `decision_tickets_opened`, `open_decision_tickets_of`, and
  `open_decision_tickets_of_controller` on `Canwu` and `CompactedCanwu`
  (inherent, not on `CanwuRun`; trusted-host reads of ground truth);
  `schedule_calendar_marks` on `Canwu` (through `gated!`) and
  `CompactedCanwu`; `CalendarMark`, `KeyedDrawRetirement`, and
  `MAX_CALENDAR_KEY_BYTES` re-exported. Every decision type was already
  re-exported.
- `canwu-military`: the public surface is new. `MilitaryPlugin<R:
  StepResolver = ParametricStepResolver>` with `new`,
  `with_step_cadence(Option<SystemCadence>)`, and `with_outcome_signal`;
  `StepResolver` (with `const IDENTITY`) and `ParametricStepResolver`;
  `CombatRulebookV1`; the command `MilitaryCommandV1` (`InstallRulebook`,
  `RegisterForce`, `ReviseForce`, `PlaceForce`, `RetireForce`,
  `OpenEngagement`, `JoinEngagement`, `SupplyInput`, `OrderAction`,
  `ReviseStepProfile`, `InvestSite`, `ReviseSiege`, `LiftSiege`,
  `OrderCrossing`, `ReviseCrossing`, `CancelCrossing`, `Step`), each command
  on an existing record naming an `expected_host_revision` that steps never
  advance; the records `EngagementStateV1`, `EngagementStepsV1` (`StepV1`),
  `SiegeStateV1`, `CrossingStateV1`, and the engagement summary;
  `ConditionInputV1`, `ForecastV1`, `EngagementReportV1`; the constants
  `MILITARY_APPLY_INGRESS`, `MILITARY_STEP_INGRESS`,
  `MILITARY_REJECTION_EVENT` (`canwu.military.command_rejected.v1`),
  `ENGAGEMENT_HELD_EVENT` (`canwu.military.engagement_held.v1`),
  `ENGAGEMENT_REPORT_KNOWLEDGE`, and `ENGAGEMENT_OUTCOME_KNOWLEDGE`. The
  0.19.0 types listed under "Upgrading" are gone. Issuers are matched
  against a force's `controllers` (any `Issuer` kind) or the rulebook's
  `trusted_issuers`. Every refusal the proposal lists is a recorded
  rejection; a step the rulebook cannot resolve holds the engagement
  (`engagement_held`) rather than failing the boundary.
- `canwu-military-reference-content`: `synthetic_rulebook_v1()` and
  `SYNTHETIC_RULEBOOK_ID` (`canwu:military:rulebook:synthetic:v1`); the
  `riverine_preindustrial` and `industrial_front` profiles are deleted.
  `canwu-military-reference` (not published): `demo_engagement_scenario()`
  and the `military_starter` example.
- `canwu-resource`: `ResourceState::identity_evidence` (field, serde
  `canwu_identity_evidence_dependencies`) and
  `ResourceState::computed_identity_evidence`;
  `ResourceHotTerminalBucketV1::evidence` and `ResourceLiveBucketV1::evidence`
  (serde `canwu_identity_evidence_dependencies`);
  `ResourceTerminalArchivePayloadV1::exact_evidence`;
  `holder_kind_can_hold_knowledge`; `install_report_grant` refuses a holder
  kind that can hold no knowledge (`InvalidDefinition`);
  `RESOURCE_STATE_FORMAT_VERSION` 6,
  `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION` 2,
  `RESOURCE_LIVE_BUCKET_FORMAT_VERSION` 2, a new `RESOURCE_SEMANTIC_HASH`.
  Refusals, each recorded: an `Acquire`, `SingleStepLease`, or
  `GrantExternalParticipant` that reserves holder reports for a holder the
  engine refuses (`invalid_authority`, which takes its operation key); a
  `RecordObservation` head whose source is not its record's current version
  (`version_conflict`) or of a kind the plugin does not read
  (`invalid_authority`).
- `canwu-production`: a new `PRODUCTION_SEMANTIC_HASH`; the runtime record's
  identity-only declaration; the command handlers' and lifecycle system's
  declared external reads add the technology `AssetBinding` and
  `ApplicationSpec` state keys (part of the plugin descriptor); a production
  evidence binding, technology binding, adoption application, or
  observation attempt of the wrong record kind is a recorded
  `invalid_domain_record` rejection before anything is read; a site report
  to a holder the engine refuses is skipped.
- `canwu-technology`: a new semantic hash; `TechnologyRecordPayload::references`
  names a domain-entity holder, operator, owner, adopter, sponsor,
  `authorized_by`, observer, `asserted_by`, assessor, or site as a `Domain`
  target under the `core` role.

The source-incompatible changes are the new enum variants
(`DecisionMutation::ExtendDeadline` and `Reassign`,
`MovementOperation::RevokeBooking`, `CapacityBookingStatus::Revoked`), the
new and renamed fields (`DecisionOptionEvaluation::bias`,
`MovementOperation::DelayLeg::retime_later_legs`, `MovementLegHoldV1`'s
`kind`, `scheduled_at`, and `retime_later_legs` for `scheduled_arrival_at`,
`MovementOrderRecordV1::schedule_shift`, `MovementReportDetailV1::schedule_shift`,
`MovementBookingRequestV1::replaces`, `MovementBookingBindingV1::replaces`,
`CapacityBooking::revocation`, `KnowledgeSeedReceipt::refusal` and
`settled_at`, `ResourceState::identity_evidence`,
`ResourceHotTerminalBucketV1::evidence`, `ResourceLiveBucketV1::evidence`,
`BoundarySystemContract::calendar` and `keyed_draw_retirement`,
`BoundaryRecord::calendar_marks`, `BoundarySummary::calendar_marks`, and
`IngressPayload::Calendar::calendar_marks`), and the rewritten
`canwu-military` surface. No `&mut self` method on `Canwu` is added outside
`gated!`. The release is therefore a minor version.

Version 0.20.0 also changes these behaviours, which are visible to existing
code and runs:

- **A dead person cannot carry.** A correspondence, retry, or delegation
  naming as carrier a person who is not alive, or a domain entity the engine
  would not publish knowledge to, is rejected (`InvalidAuthority`); 0.19.0
  admitted a dead person. A carrier that becomes so after admission skips the
  start or the retry; an attempt already in flight continues, and only a
  seizure report to it is withheld.
- **A seed receipt no longer means "published".** Every admitted seed key
  settles to one receipt; a refused seed publishes nothing, spends its key,
  and references its holder only when the holder accepts knowledge.
- **Held legs.** A `DelayLeg` on a leg that has not departed holds its
  departure instead of being refused. A repeated hold of one due keeps the
  bound of the first hold. A hold ends when its due settles, when `StartLeg`
  or `CompleteLeg` acts on the leg, when the leg fails, or when a reroute or
  cancellation closes the revision; with `retime_later_legs` the elapsed part
  of the hold (at most its extension) is added to the schedule shift when it
  ends, so later legs depart at `later(at, planned_departure_at +
  schedule_shift)`. Without it the later legs keep their planned times, as
  in 0.19.0.
- **Booking windows.** A booking must lie inside its leg's planned window
  moved by the order's schedule shift plus the pending re-timing hold's
  extension; a held departure moves its own leg's window to open at the
  hold's `until`. A booking requested before a re-timing hold keeps its
  window and expires if the re-timed departure passes it, unless replaced. A
  revoked booking fails its leg at departure (operations settle before dues)
  unless replaced; a replacement cancels a `Requested` original and releases
  a `Confirmed` one.
- **Superseded dues leave the queue.** `pending_ingress()` no longer lists
  the leg-due packet an operation or hold replaced, no boundary wakes for it,
  and each withdrawal is a `PluginCancellation` ingress record of the
  boundary that withdrew it. Each order's final due is scheduled once, and
  not again when the packet queued earlier already carries it (re-stating a
  hold with the same `until` queues no second packet). A due replaced in the
  boundary of its own time is skipped as stale, as before.
- **Option biases apply before the near-equivalence margin**, so a bias can
  make or break a tie-break; blocked and excluded options are not scored and
  carry no bias.
- **A ticket's deadline and controller may move.** An extended ticket
  survives its old deadline and expires at the new one; after a `Reassign`
  only the new controller resolves, and a host response or pending tie-break
  computed for the old version is refused as stale.
- **Decision state is committed differently.** The admission batch is part
  of the decision commitment, so every checkpoint hash and state commitment
  of a run with decision state differs from 0.19.0 even without a new
  mutation; a boundary that opens nothing empties the batch.
- **Completion reports.** A dirty report grant with no observation head, or
  with a holder the engine refuses, leaves the dirty set at once, whatever
  the publication capacity, and every ready lease that reserved it gives its
  report up (0.19.0 re-woke the report system every boundary and rewrote the
  live root). Several completions of one holder that reserved one grant are
  all served, or all given up, by the boundary that takes the grant (0.19.0
  released one and left the others waiting). A lease completed after the
  head's revision waits for a newer head, with nothing waking for it.
- **Resource roots near their byte cap** reach no room (`NoRoom` skips, or
  `limit_exceeded` where a limit is measured) a little earlier, since the
  live root's identity declaration counts toward `max_state_bytes`.
- **A seal or a continuation checkpoint is refused with `ArchiveNotReady`**,
  the run unchanged, when a declared version does not exist at its cut. A
  run's own boundaries never cite such a version (every citation is proven
  when it is first persisted); a scenario that installs hot records or heads
  citing boundary versions the run never established still does, until the
  citing record is archived or replaced. In 0.19.0 the same states sealed
  and then failed on load.
- **Production refuses a wrong record kind before reading it**, as a
  recorded `invalid_domain_record` rejection, where 0.19.0 failed the
  boundary with `UndeclaredStateRead`.
- **Calendar boundaries.** A keyed system is not woken
  by an unmarked boundary of its cadence; calendar ingress due at one
  instant is still merged into one boundary, marks included; knowledge
  reservations count a keyed publisher as due only on its marks. A system
  without a key, and a host that never marks, behave exactly as in 0.19.0.
- **Retired keyed draws.** A request with a retired
  address is a fresh draw: it needs fresh operation evidence, records a new
  draw record under a new ID, returns the same value for the same bound and
  purpose, and is no longer refused as `RandomOperationConflict` for other
  evidence, bound, or purpose. A journal restore drops what retires before
  each draw it rebuilds, so a journal may draw one address again after it
  retired, and drawing it again before is still refused.

Upgrading from 0.19.0, for hosts and plugin authors:

- **Pin `=0.20.0`** for `canwu-api` and every extension. Nothing earlier
  loads.
- **A correspondence host** that worked around downstream gap G-72 by using
  persons as parties may now name a domain entity (holder policy `Allowed`)
  as sender, recipient, carrier, or seed holder; its prepared dispatch names
  a domain-entity sender by its domain record, and its commands for that
  entity use `DecisionOrigin::Institution`. A dead person can no longer
  carry. A host that withheld seeds or seizure reports for dead holders may
  keep doing so; the engine now refuses them itself. Check
  `KnowledgeSeedReceipt::refusal` wherever a receipt meant "seed installed",
  and send a corrected seed under a new key. `published_at` is now
  `settled_at`, and struct literals add `refusal`.
- **A movement host** adds `retime_later_legs` to every `DelayLeg` (a
  `DelayLeg` without it is an unknown shape: refused at admission as a
  command with `InvalidPayload`, ignored as an incident, with no movement
  outcome recorded), passes `retime_later_legs: true` to keep later legs on
  their planned spacing (in 0.19.0 they departed at the held arrival), holds
  a leg that has not departed with `DelayLeg` instead of a `Reroute`, reads
  `MovementLegHoldV1::scheduled_at` and `kind` for `scheduled_arrival_at`,
  adds `RevokeBooking` and `Revoked` arms to exhaustive matches of
  `MovementOperation` and `CapacityBookingStatus`, adds `replaces` (`None`),
  `schedule_shift`, and `revocation` to struct literals, lets a pool's
  custodian or an incident revoke a confirmed booking and the owner replace
  it with a request naming it, and no longer expects superseded leg-due
  packets in `pending_ingress()`.
- **A decision host** holds a ticket back with `ExtendDeadline` instead of
  cancelling and reopening it under a new ID, delegates an open ticket with
  `Reassign` (to a registered controller of the same decision maker, or of
  the same seat where the parent's lineage requires it), finds a boundary's
  new tickets with `decision_tickets_opened` from a boundary system that
  declares `StateKey::core_decisions()` (or the latest settled boundary's
  from `Canwu`) and a desk's with `open_decision_tickets_of_controller`,
  declares a doctrine's preference with `with_option_bias` rather than a
  factor (its `GuardedUtilityPolicy` then has a new semantic hash, so
  re-register the binding), adds `ExtendDeadline` and `Reassign` arms to
  exhaustive matches of `DecisionMutation`, sets `bias` in struct literals
  of `DecisionOptionEvaluation`, and names the public field `option_biases`
  in any struct literal of `WeightedUtilityEvaluator` (or builds it with
  `new` and `with_option_bias`).
- **`canwu-military` is rewritten.** The catalog, operation, combat,
  occupation, knowledge, provider-outcome, and ledger records, the
  `military-operation` stream, the `military_report` schema, the
  acknowledgement ingress, and the commands `OrderMarch`, `PlanOperation`,
  `Recruit`, `TrainAndEquip`, `Recon`, `PrepareAmbush`,
  `ExecuteSpecialOperation`, `EstablishOccupation`, `SetOccupationPolicy`,
  and `MilitaryAdministrationAction` are gone. A host installs a
  `CombatRulebookV1` (by scenario or `InstallRulebook` from an issuer the
  rulebook trusts), constructs `MilitaryPlugin::<R>::new()` with
  `ParametricStepResolver` or its own `StepResolver` type, chooses
  `with_step_cadence(Some(cadence))` or drives stepping with the trusted
  `Step { up_to }` command, registers forces with `RegisterForce`, places
  them on arrival with `PlaceForce`, opens engagements, sieges, and crossings
  by command, supplies condition and environment inputs per engagement-day,
  and applies the `engagement_summary` or the optional outcome signal.
  Commands name an `expected_host_revision` that steps never advance.
  Issuers are matched against a force's `controllers` (any `Issuer` kind) or
  the rulebook's `trusted_issuers`. A host that reads
  `canwu-military-reference-content` takes `synthetic_rulebook_v1()`; the
  two synthetic profiles are gone. No 0.19.0 military record loads.
- **A resource or production host** rebuilds its scenario roots with the
  0.20.0 types (`ResourceState::into_records` writes state format 6 and
  bucket format 2 with their declarations; a hand-built root whose
  declaration is not the computed one is refused at installation), gives
  every report grant a holder that can hold knowledge (a core organization,
  resource, route, or territory, or a person given as an entity, is refused
  at `install_report_grant`), reserves holder reports only for holders the
  engine accepts (a lease, single-step lease, or participant grant for
  another is a recorded `invalid_authority` rejection), records a provider's
  observation head at or after the completion's revision when it wants the
  mandatory report (otherwise the participant archives without one), cites
  only current versions of kinds the resource plugin reads in a
  `RecordObservation` head, may now cite technology asset bindings and
  application specs from production, and installs technology records that
  name a domain-entity holder or site as its record. A continuation
  checkpoint or seal taken mid-lease now loads.
- **A host with several calendars** sets
  `contract.calendar = Some("<calendar>".into())` on a system that should
  wake only on one calendar's periods and schedules that calendar's period
  starts with `schedule_calendar_marks`; it marks every calendar a keyed
  system should see, because an unmarked `schedule_calendar_boundary` wakes
  only unkeyed systems. Code that builds `BoundaryRecord` or
  `BoundarySummary` with a struct literal, or matches
  `IngressPayload::Calendar { cadences }`, adds `calendar_marks` (or `..`);
  `BoundarySystemContract::new` fills the two new contract fields.
- **A plugin that bounds its keyed-draw ledger** adds
  `KeyedDrawRetirement::new(stream, after)` to its contract's
  `keyed_draw_retirement`, with `after` no shorter than the time anything
  retries the address or cites the draw, and expects a retry after that to
  draw afresh. Declaring either feature changes the plugin descriptor, so a
  run is restored and replayed only with the same declaration. Nothing
  changes for a host or plugin that uses neither.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.20.0; nothing from 0.19.0 loads.

Known limits carried by this release, each stated in its proposal:

- Correspondence: `canwu-information` still pins a party: its dispatch
  `sender` and `intended_recipient`, delivery-attempt `recipient`, and
  access `holder` roles refuse a retired target, so a domain entity that sent
  or received a dispatch cannot be retired while those records exist; only a
  party that appears in correspondence records alone (a carrier, a seed
  holder, an opportunity candidate) is retirable. Every change to a party's
  entity record re-validates each correspondence record that references it,
  and a change whose referencing records pass the runtime's affected-record
  closure (16,384) fails its owner's boundary. Planning-time failures still
  fail the boundary (a carrier ledger whose network does not build, a
  missing recipient address, a ledger past the bounded query, a start with
  no route); the seed check covers only what one fact states. Correspondence
  plans with plain `plan_route` and keeps no `RoutingIndex` across planning
  reads. A refused seed spends its key. A delegating sender still learns of
  a seizure only from the application, and a withheld report is not
  redirected. An attempt in flight keeps its carrier. Many command-handler
  refusals of `initiate_correspondence_v1` and `resolve_correspondence_v1`
  are still raised as `InvalidDomainRecord`, which the engine does not count
  as an expected command rejection, so they fail the command's boundary as
  in 0.19.0 (a malformed key or profile, a zero execution or dispatch
  version, a deadline before admission, a prepared dispatch that is missing,
  stale, not prepared, not single-recipient, or of another channel profile,
  a sender that does not match it; a missing operation, an overlapping
  information operation, a recovery the state does not allow, a non-terminal
  attempt or inactive dispatch): engine finding E-49, pre-existing. Seeds
  that fit one directive but together pass the boundary's publication budget
  still fail the boundary, as do a domain-entity carrier deleted in the
  boundary its start or retry settles, an opportunity naming a missing or
  deleted party, and an interceptor the access `holder` role refuses
  ([known limits](proposals/correspondence-domain-parties.md#known-limits)).
- Movement: one schedule shift per order, so a re-timing hold moves every
  later leg of the revision by the same amount (a host that wants only some
  moved reroutes, and a reroute resets the shift); lateness no re-timing
  hold caused is absorbed as in 0.19.0; repeated holds of one due keep the
  first bound and the latest hold's `retime_later_legs` decides whether the
  whole time since that bound is re-timed; a booking requested before a
  re-timing hold keeps its window; a revocation settled in the boundary of
  the leg's departure due fails the leg (hold the departure in the same
  boundary to make it wait); only a confirmed booking can be revoked; pool
  custodians receive no movement report (E-43), so the host reads the
  runtime to name the bookings it revokes; replacements count against
  `bookings_per_execution` (16); a boundary that replaces a future due reads
  the plugin's cancellable ingress once (a walk of the run's pending ingress
  queue) and each withdrawal adds one cancellation record; holds still count
  against the outcome quotas (1,024 per command holder and 16,384 per
  runtime); `CompleteLeg` still arrives a held leg at once
  ([known limits](proposals/movement-holds-and-revocation.md#known-limits)).
- Decisions: a ticket without a deadline cannot gain one, and no mutation
  shortens or removes a deadline; `Reassign` re-checks lineage only against
  a hot parent and does not compare the two controllers' policies; the
  host's `decision_tickets_opened` shows only the latest settled boundary's
  tickets, so a host that settles several boundaries before reading keeps
  its own list or reads from a boundary system; there is no list by seat,
  definition, or deadline window, and the end-of-boundary sweep of tickets
  whose person became unavailable still scans the hot tickets; option biases
  are keyed by option ID, so a policy shared by ticket definitions that
  reuse an option ID applies the same bias to both
  ([known limits](proposals/decision-deadlines-reassignment-and-reads.md#known-limits)).
- Military: no failure-mode model (a host builds bounded contingency in its
  resolver); two sides per engagement, a third party fighting as a separate
  engagement at the same site; no automatic contact, hostility, detection,
  or surprise; vessels are components, with no boarding, wind, or current
  channel beyond what the host folds into component values; one wave size
  per crossing; reports are bands from `band_cuts`; retired records stay in
  the store and are validated at every load (about 2 KB per closed fight for
  the run's life); its keyed draws stay indexed for the run unless the host
  declares a retirement; an outcome signal whose target
  ingress no plugin registered fails the first closing boundary; a host
  resolver that panics is host code; and no second independent host has
  adopted the crate yet: together engine finding E-51
  ([known limits](proposals/military-engagements.md#known-limits)).
- Resource and production: the bucket declarations are not counted in
  `max_state_bytes` (each repeats evidence its entries already carry), the
  live root's declaration is; a version a hot record cites is kept as
  membership for as long as the record is hot, so a run that never archives
  keeps it until the candidate budget forces a commit; a reserved report
  whose grant has an older head waits for a newer one, the completed
  participant staying in the live root within the participant budget; a
  holder that becomes ineligible after its report was reserved has the
  report given up when it falls due, and one that becomes eligible again
  gets reports only once its grant is dirtied again; a host-supplied version
  of a kind the plugin does not read in a lease's or participant's locked
  target, an acquisition's envelope evidence, or a prepare's targets is
  still a skip with a trace or an admission refusal that leaves the
  operation key free; technology checks other than references (authority
  subjects, knowledge holders) are unchanged, and whether every technology
  operation accepts a domain-entity holder end to end is not covered by a
  test. External completion participants that end `Released`, `Expired`, or
  `Rejected` stay in `ExternalCompletionParticipantBookV1::grants` for the
  run, because each coordinator acknowledges a participant's end by reading
  it from the resource root's current version and the resource plugin learns
  of no acknowledgement; after 1,024 have accumulated
  (`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`), `grant` refuses every new
  participant for the run as a recorded `limit_exceeded`. The fix is a
  retirement the coordinator triggers once it has acknowledged, a change to
  the production and force-supply coordinator protocols: engine finding E-50,
  pre-existing; they declare no evidence meanwhile
  ([known limits](proposals/resource-continuation-and-completion-reports.md#known-limits)).
- Calendar marks and keyed-draw retirement: a mark says
  that a period starts, not which one, so a system that needs the month's
  number computes it from the time and its own calendar; the number of marks
  a calendar ingress carries is not capped (the host is trusted); a boundary
  the host settles directly through `BoundaryRequest` has no marks and queues
  them as calendar ingress at the same instant instead. A conflict across a
  retirement is not detected (after `after`, reusing an address with other
  evidence, bound, or purpose draws instead of failing); retirement is by
  simulated time only, not by whether a record still cites the draw; each
  retiring draw adds one small entry to the retirement map while it is live,
  and memory falls only for streams that declare a retirement
  ([known limits](proposals/calendar-marks-and-draw-retirement.md#known-limits)).
- Every limit of the 0.19.0 entry stands except the stale leg-due packets
  of `DelayLeg` (engine finding E-48) and the correspondence half of the
  malformed connection knowledge (engine finding E-41), which this release
  fixes.

The hash algorithms are unchanged. The engine version in every checkpoint
hash changes, first-party plugins that take their plugin version from the
crate version report a new one, and the exact engine-version check rejects
0.19.0 saves; retain the 0.19.0 engine to read them.

Version 0.19.0 is a pre-1.0 minor release. Its changes come from the
packages that close the downstream gaps and engine findings filed against
0.18.0, each with its own proposal:

- [movement leg delay and current incident evidence](proposals/movement-delay-leg.md)
  (`canwu-movement`: downstream gap G-64, engine finding E-44);
- [pending ingress read](proposals/pending-ingress-read.md)
  (`canwu-sim`, `canwu-api`: downstream gap G-62);
- [resource transit, account place, and external inflow](proposals/resource-transit-place-and-inflow.md)
  (`canwu-resource`: downstream gaps G-63, G-65, G-67, and G-68 and engine
  finding E-45; downstream gap G-66 is closed by documentation only).

What changed, in one list:

- Movement gains a **leg hold**: the operation `DelayLeg { execution, leg,
  until, reason }` holds a departed current leg until an absolute instant
  no earlier than the settling boundary or the leg's **scheduled arrival**
  (its departure plus its planned duration), so later delays lengthen,
  shorten, or lift the hold but never make the leg faster. The owner, the
  operator, or an incident with current evidence requests it; only the
  latest hold is kept; owner and operator reports show it, and a delayed
  remote observer learns of it only from the arrival. `Reroute` stays
  refused while a leg is departed.
- Incident evidence and an order's delivery attempt must now be the current
  version of their record (a superseded version is refused even while
  retained), so a sealed run and its replay decide alike; an order whose
  delivery-attempt record is revised before it settles is refused, and the
  host resubmits it with the new version.
- `pending_ingress()` on `Canwu`, `CompactedCanwu`, and `CanwuRun` lists
  every queued `IngressRecord` in queue order, including the records a seal
  or a continuation restore pinned, so a host can list its pending commands
  after a load. A trusted-host read: it holds every source's payloads
  unfiltered. `CanwuRun` gains a required method.
- A resource transfer can lose part of its escrow and stay open (a **partial
  transfer loss**, `RecordTransferLoss`), and acceptance credits the demand
  with what is accepted, so a loss reopens that much of it; an allocation
  pass counts escrow in flight as drawn.
- A transfer carried by a multi-leg execution records each leg and handoff
  in order in its **link history** (`ResourceTransfer::link_history`, at most
  16 entries, 14 in transit), kept through completion and into the archive.
- The host application moves an account to another place with the host-only
  **account rescope** (`RescopeAccount`, queued with
  `enqueue_resource_account_rescope`), citing the current version of the
  record of the move.
- A custodian books value from outside the modelled accounts as a tracked
  **external inflow credit** (`Credit` with `ExternalInflow`), the
  counterpart of `ExternalOutflow`, under a host-issued single-step lease
  bound to exactly that credit: a lease's issuer can bind it to the one
  operation it authorizes (a **lease operation binding**,
  `CompletionOperationBindingV1`), and every redemption checks the binding.
  Every inflow credit's outcome keeps its evidence (E-45).
  `RESOURCE_STATE_FORMAT_VERSION` 5.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.19.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.19.0"` and the
same version of every extension. Nothing written by 0.18.0 is read by
0.19.0. There is no migration and no decoding of an old shape: the exact
engine-version check refuses every 0.18.0 snapshot, checkpoint journal, paged
checkpoint, continuation checkpoint, replay journal, evidence segment, and
scenario that records its engine version, and a run with the movement or
resource plugin would also be refused by its semantic hash, a resource root by
its state format 5 as well. The engine's persistence formats
(snapshot 9, commitment 6, checkpoint/journal 6, paged checkpoint 7,
continuation checkpoint 3) are unchanged, so an old save is refused by its
engine version alone. A scenario built with 0.18.0 types is rebuilt with the
0.19.0 types: a movement runtime root installed with a departed leg gives
that leg its scheduled arrival as its arrival due, or a hold, and a resource
root installed with `ResourceState::into_records` encodes at state format 5
(an `ExternalInflow` credit source is a record version). Retain the 0.18.0
engine to read 0.18.0 data.

Formats and schemas that change, each deliberately versioned:

| Item | 0.18.0 | 0.19.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal, paged-checkpoint, and continuation-checkpoint formats | 9, 6, 6, 7, 3 | 9, 6, 6, 7, 3 | shape unchanged; the engine version in every checkpoint hash changes; `pending_ingress` reads current state and changes no persisted field, journal, hash, or replay input |
| `MovementOperation` (command and incident payloads) | 10 variants | 11 variants | adds `delay_leg { execution, leg, until, reason }` |
| `MovementOrderRecordV1` (in the runtime record `canwu.movement:runtime`) | — | — | `hold: Option<MovementLegHoldV1>` (`leg`, `scheduled_arrival_at`, `until`, `reason`, `held_at`), omitted when `None`, so a runtime with no hold encodes as before |
| `MovementState::validate` | a departed leg has an arrival due | the arrival due time is checked | a departed leg's arrival due equals its scheduled arrival, or the hold's `until` when a hold exists; a hold names the departed leg, keeps the derived scheduled arrival, ends no earlier than it, was set between the departure and `until`, and has a bounded reason; no hold exists without a pending arrival. Applied at activation, at each load of the runtime, and to every candidate |
| `MovementReportDetailV1` (report payload) | — | — | `hold: Option<MovementLegHoldV1>`, omitted when `None`; a report without a hold, its digest included, is byte-identical |
| `MOVEMENT_SEMANTIC_HASH` | `2d3c7d8e…a383` | `6cf78f1f…550e` | BLAKE3 of the string recorded in the proposal |
| `movement_report` knowledge schema hash | `31cf5c80…1e3a` | `81cf8978…4f11` | BLAKE3 of the string recorded in the proposal; the schema id stays at version 1 |
| `movement_incident_v1` descriptor description | "…leg failure, reroute, or handoff" | "…leg failure, delay, reroute, or handoff" | part of the plugin descriptor |
| `RESOURCE_STATE_FORMAT_VERSION` | 4 | 5 | `ResourceTransfer` gains `link_history: Vec<ResourceTransferLinkV1>` (`progress`, `transport`, `evidence`), omitted while empty; an open transfer keeps its transport evidence in `link_history` only, its `exact_evidence` empty until its terminal disposition, and the payload-required continuation declares the history's evidence; `ResourceOperationRequestV1` gains `record_transfer_loss` and `rescope_account`, `ResourceOperationKind` gains `rescope_account`, and `ResourceCreditSourceV1::ExternalInflow` encodes a record version (was an evidence reference). Validation refuses a link history its advances could not have recorded (more than 16 entries or 14 in transit, a transition `advance_transfer` does not admit, a `transport` that is not the last link, an open transfer in a state its history does not leave or with `exact_evidence`, an accepted transfer accepted neither after an arrival nor locally before any link) and an applied `Credit` or `RescopeAccount` outcome without exactly one piece of evidence. An ended demand whose consumed leg an open transfer draws on stays in the live root, with its reservation and leg, until that transfer's terminal disposition; validation refuses an ended demand that is neither an archive candidate nor held back by the same rule the closure waits on (an active reservation, a reserved leg, or an open transfer drawn on its legs): a leaked closure |
| `EligibilityEnvelopeV1` (completion lease envelopes) | — | — | gains `operation_binding: Option<CompletionOperationBindingV1>` (`kind`, `quantity`, and an optional `disposition`, omitted while `None`), omitted while `None`, so an unbound envelope, its digest, and every 0.18.0 lease record encode as before; a bound envelope digests its binding. Lease book validation (restore and `validate`) also requires each certificate's `eligibility_envelope_digest` to equal its acquisition's envelope digest |
| Resource archive | blob format 1 | blob format 1 | an archived transfer carries its `link_history`; archive validation also refuses a terminal transfer whose accepted, lost, returned, and let-out quantities do not add up to its quantity, or whose link history is not valid. A loss of an open transfer is a hot terminal record from the moment it is recorded and may be archived before its transfer |
| Resource ingress | — | — | new internal ingress `resource_account_rescope_v1` (`RESOURCE_ACCOUNT_RESCOPE_INGRESS`); tracked commands admit an external-inflow `Credit` and `RecordTransferLoss`; adapter ingress admits `RecordTransferLoss` |
| `RESOURCE_SEMANTIC_HASH` | `56b1daef…6778` | `3a1e04cb…32ac` | BLAKE3 of the string recorded in the proposal |

Semantic identities that differ from 0.18.0: `canwu-movement` and
`canwu-resource`.
The other first-party plugins keep their semantic hash constants. As with any
version change, the engine version in every checkpoint hash changes and
first-party plugins that take their plugin version from the crate version
report a new one.

New and changed public contracts, by crate:

- `canwu-movement`:
  - `MovementOperation::DelayLeg { execution, leg, until, reason }`, a new
    variant (`MovementOperation::execution` returns its execution). A
    command from the order's owner or operator, or a `movement_incident_v1`
    incident (the incident allow-list gains it). Its checks, each a recorded
    rejection on the operation's outcome, in order: for an incident, the
    operation is on the allow-list (`Unauthorized`) and its evidence is the
    current version of its record (`Evidence`); the execution is known
    (`NotFound`) and the command holder is its owner or operator
    (`Unauthorized`); the reason is a non-empty, trimmed label of at most 256
    bytes (`InvalidOperation`); `leg` is the current leg and is `Departed`
    (`InvalidState`); `until` is no earlier than the settling boundary and no
    earlier than the scheduled arrival (`InvalidOperation`); `until` is
    within `MovementLimitsV1::time_bound_minutes` (`LimitExceeded`); the
    candidate runtime validates (`InvalidState`).
  - `MovementLegHoldV1 { leg, scheduled_arrival_at, until, reason, held_at
    }`, re-exported from the crate root, kept as `MovementOrderRecordV1::hold`
    (one per order) and shown as `MovementReportDetailV1::hold`. Each
    accepted delay replaces it; lifting a hold is `until ==
    scheduled_arrival_at`, and the lifted hold stays, with its reason and
    time, until the leg arrives. It clears when the leg arrives (by its due
    or by `CompleteLeg`), fails, or the execution closes. Re-stating a hold
    with the same `until` is accepted and updates the reason and time.
  - `MOVEMENT_SEMANTIC_HASH` has a new value.
  - `MovementIncidentV1::evidence` and `MovementOrderRequestV1::delivery_attempt`
    must be the current version of their record when the operation settles,
    refused otherwise as a recorded `Evidence` rejection ("incident evidence
    must be the current version of its record", "the delivery attempt must
    be the current version of its record").
  - New variant and new public fields: source-incompatible for exhaustive
    matches of `MovementOperation` and for struct literals of
    `MovementOrderRecordV1` and `MovementReportDetailV1`.
- `canwu-sim`: `Simulation::pending_ingress` and
  `CompactedSimulation::pending_ingress`, each `impl Iterator<Item =
  &IngressRecord>` over the scheduler's queue in queue order (due time,
  ingress class, priority from the highest, issue time, and ID), each key
  resolved to the retained record or the pinned one. A record leaves when a
  boundary admits it or a cancellation withdraws it; a record still queued
  at or before `now` (zero-delay work for the next boundary at the same
  instant) is listed; a `PluginCancellation` record is never queued, so it is
  never listed. Additive.
- `canwu-api`:
  - `Canwu::pending_ingress` and `CompactedCanwu::pending_ingress` (`impl
    Iterator<Item = &IngressRecord>`) and the required trait method
    `CanwuRun::pending_ingress` (`Box<dyn Iterator<Item = &IngressRecord> +
    '_>`, so the trait stays usable as `dyn CanwuRun`). Never on
    `SimulationView` or `CanwuViewer`; there is no lookup by ID. A type
    outside the workspace that implements `CanwuRun` adds it.
    Source-incompatible for such implementations only.
  - `CompactedCanwu::ingress_log` still returns the retained tail only; its
    documentation points to `pending_ingress`.
- `canwu-resource`:
  - `ResourceOperationRequestV1::RecordTransferLoss(ResourceTransferLossRequestV1
    { operation_key, loss_id, transfer, expected_transfer_revision, quantity,
    cause, at, completion_certificate })`: in every state that is not
    terminal, any number of times, the transfer keeps its state, `escrow`
    falls and `lost` grows by `quantity`, its revision advances, and a
    `ResourceLoss` with `account: None` and `transfer: Some(..)` counts as
    admitted loss; the outcome is of kind `Loss` (shared with `RecordLoss`).
    The quantity is above zero (`invalid_definition`) and below the escrow
    (`invalid_lifecycle`). The certificate locks the transfer at the expected
    revision and, for a domain-record cause, that record version, and the
    loss completes only its own lease. A tracked command comes from the
    transfer's controller (the source custodian, or the grantee of a
    transfer started under an access grant); adapter ingress carries it with
    the cause as provider source.
  - `AdvanceTransfer` admits `InTransit → InTransit` when the new
    `TransportExecutionLink` names the execution of the current link and a
    new leg not lower than the current one or a handoff the transfer has not
    recorded (`invalid_lifecycle` otherwise); each advance appends a
    `ResourceTransferLinkV1 { progress, transport, evidence }` to
    `ResourceTransfer::link_history`, at most `MAX_RESOURCE_TRANSFER_LINKS`
    (16) entries, 14 in transit, so an intermediate advance past that is a
    recorded `limit_exceeded` rejection, while an arrival, a return, and a
    terminal disposition are always admitted. `transport` stays the last
    link.
  - `ResourceOperationRequestV1::RescopeAccount(ResourceRescopeAccountRequestV1
    { operation_key, account, expected_account_revision, place_scope,
    evidence })` and `ResourceOperationKind::RescopeAccount`, queued only by
    the host with `enqueue_resource_account_rescope(run, due_at, &request)` on
    `RESOURCE_ACCOUNT_RESCOPE_INGRESS` (`resource_account_rescope_v1`). It
    needs no completion lease, advances the account revision, and keeps
    `evidence` in its outcome. Refusals, each recorded: the account is missing
    (`not_found`), the revision is stale (`version_conflict`), a transfer that
    is not terminal names the account (`invalid_lifecycle`), a local
    completion lease or an external participant grant locks its current
    revision (`invalid_lifecycle`), the evidence is not its record's current
    version (`version_conflict`; the helper also refuses it when queuing) or
    not of one of the plugin's adapter evidence kinds (`invalid_authority`). A
    tracked command carrying it is refused at admission (`InvalidAuthority`),
    adapter ingress refuses it, and a packet another plugin schedules on the
    ingress is skipped with `failed_settlement_checks`.
  - `ResourceCreditSourceV1::ExternalInflow` holds a `DomainRecordVersionRef`
    (was an `EvidenceRef`). A `Credit` with it is admitted as a tracked command
    from the account's custodian under a single-step lease bound to exactly
    that credit; adapter ingress keeps its 0.18.0 path. Every applied credit
    outcome keeps exactly one piece of evidence (the inflow's record, a
    production credit's source). A tracked production `Credit` is refused with
    a message naming the production output batch ingress.
  - `CompletionOperationBindingV1 { kind, quantity, disposition }` with `new`,
    `with_disposition`, and `admits`; `ResourceTransferDispositionKindV1`
    (`Accept`, `AcceptLocal`, `Lose`, `Return`, `ExternalOutflow`) and
    `ResourceTransferDispositionV1::kind`;
    `EligibilityEnvelopeV1::operation_binding` and
    `EligibilityEnvelopeV1::bound_to`. The issuer (the host through the
    completion ingress, or a coordinating plugin) binds a lease; a holder's
    tracked `Acquire` whose envelope carries a binding is a recorded
    `invalid_authority` rejection. Every redemption checks the binding: the
    same kind, the same disposition when the binding names one, and the
    quantity the operation moves (the credit, outflow, or loss quantity; the
    allocation leg's quantity for `Consume` and `BeginTransfer`, each leg's
    own for `BeginExchange`; the items' legs together for `ConsumeBatch`;
    the escrow a `CompleteTransfer` disposition settles); a mismatch is a
    recorded `invalid_authority` rejection.
  - `ResourceOperationRequestV1::completion_certificates` and
    `ResourceOperationRequestV1::loss_identity`. Additive.
  - New variants of the exhaustive enums `ResourceOperationRequestV1` and
    `ResourceOperationKind`, and new fields of `ResourceTransfer` and
    `EligibilityEnvelopeV1`: source-incompatible for exhaustive matches and
    struct literals.
- `canwu-economy-reference` (not published) builds its harvest credit's
  `ExternalInflow` from the record version directly, and that credit's
  outcome now keeps the harvest record as its evidence.

The source-incompatible changes are the new enum variant
(`MovementOperation::DelayLeg`), the new struct fields
(`MovementOrderRecordV1::hold`, `MovementReportDetailV1::hold`), and the
required `CanwuRun` method, the new resource variants
(`ResourceOperationRequestV1::RecordTransferLoss` and `RescopeAccount`,
`ResourceOperationKind::RescopeAccount`), the new resource fields
(`ResourceTransfer::link_history`, `EligibilityEnvelopeV1::operation_binding`),
and `ResourceCreditSourceV1::ExternalInflow` holding a
`DomainRecordVersionRef`. The release is therefore a minor version.

Version 0.19.0 also changes these behaviours, which are visible to existing
code and runs:

- **Current evidence in movement (E-44).** An incident's `evidence` and an
  order's `delivery_attempt` must be the current version of their record
  when they settle. 0.18.0 checked both with
  `domain_record_version_evidence_exists`, whose answer for a superseded
  version depends on retained evidence: an unsealed run and exact replay
  found it, a sealed run did not, so a boundary could decide differently in
  a sealed run and its replay. Now a superseded version is refused in every
  run, even while it is retained. An application that revises its evidence
  record between reporting an incident and its settlement cites the new
  version, or reports after the revision; an order whose delivery-attempt
  record is revised between the order's submission and its settlement is
  refused, and the host resubmits it with the new version. The order's
  authority basis already had to be current, and a reroute's
  `ExternalCondition` reads only the record's current version number, so no
  movement decision reads retained evidence.
- **A departed leg's arrival due is checked.** A movement runtime whose
  departed leg's arrival due is not its departure plus its planned duration,
  and that holds no `MovementLegHoldV1`, is now invalid: a scenario-installed
  runtime root (`MovementState::into_initial_record`) with such a leg is
  refused at load, and so is any restored runtime. Every runtime the plugin
  writes satisfies the rule, since a departure always schedules its arrival
  at the departure plus the planned duration.
- **Held legs.** A delay replaces the order's `pending_due`. Operations
  settle before due packets in one boundary, so a delay settled in the
  boundary of the arrival it replaces wins and the replaced arrival packet
  is skipped as stale; the stale packet of an earlier hold is skipped the
  same way at its time. `CompleteLeg` still arrives a held leg at once and
  `FailLeg` still fails it; both clear the hold. A later leg whose booking
  expires while an earlier leg is held fails with `capacity_unavailable`
  when it is due to depart, through the existing recorded leg failure. A
  delay creates no itinerary revision and no leg, so a resource transfer's
  `TransportExecutionLink` to the execution and leg stays valid.
- **Movement reports.** Owner and operator reports carry the hold, and its
  `held_at` is an event time of detailed reports only, so a delayed remote
  observer's report never changes for a hold. A report without a hold is
  byte-identical to 0.18.0's, so nothing is republished because of the
  change.
- **Pending ingress.** `pending_ingress` reads only current state; a sealed
  run, a continuation-restored run, and their unsealed twin list the same
  records in the same order.
- **Resource demands are credited with what is accepted.** Acceptance credits
  the transfer's demand with the escrow accepted, not with the allocation
  leg; without a partial loss the two are equal. A transfer lost whole,
  returned, or let out credits its demand nothing, as before.
- **Escrow in flight counts as drawn.** An allocation pass counts the escrow
  of the open transfers drawn on a demand beside its active reservations, in
  the quantity it still needs, in what remains of its minimum useful
  quantity, and in the guard that rejects it for its minimum, so it never
  allocates escrow in flight again (0.18.0 did, a transfer start having
  consumed the reservation) and never rejects a demand for its minimum while
  a transfer for it is in flight. A returning transfer (`ReturnPending`) is
  not in flight for its demand: it is never accepted, so its escrow is needed
  again as soon as it turns back. A loss or a return gives back exactly what
  it takes, which the next pass may supply.
- **A demand that ends in flight.** A demand cancelled, expired, or rejected
  for its minimum while a transfer drawn on it is open keeps its terminal
  status when the transfer is accepted: `fulfilled` counts what was delivered,
  a fulfillment record names it, and the demand rejoins no due, expiry, or
  dirty index. Its closure (the demand, its reservations, and its consumed
  legs) is held in the live root until no open transfer draws on its legs and
  becomes an archive candidate at that transfer's terminal disposition, so an
  acceptance never finds its allocation leg archived.
- **Amendments cannot undercut what is committed.** An `AmendDemand` that
  asks for less than the demand's fulfilled, actively reserved, and in-flight
  quantities together (returning escrow excluded) is a recorded
  `invalid_lifecycle` rejection. 0.18.0 compared `requested` with `fulfilled`
  only, so a later acceptance could fulfil the demand while a reservation was
  still active, or exceed it.
- **`Lose` adds to `lost`.** A `CompleteTransfer` with `Lose` adds the escrow
  left to `lost` (0.18.0 set it), so a transfer's partial losses and its
  final loss add up.
- **Tracked commands and leases.** A tracked command is refused at admission
  (`InvalidAuthority`), so it settles nothing and takes no operation key,
  when it redeems any lease whose expected participants or participant
  grants name another plugin (not only for an inflow), when its lease's
  binding does not admit it, and, for an external-inflow `Credit`, when its
  lease is unbound; the operation the lease was issued for then settles
  under its key. Another plugin's lease that appears only at settlement is a
  `failed_settlement_checks` skip, which takes no key. A holder's tracked
  `Acquire` cannot write a binding. A bound lease is redeemed only by its
  operation, on every path.
- **Held closures need room.** A terminal transfer disposition whose demand
  closure does not fit the archive candidates is a no-room skip, sent again
  when room returns, not a recorded `limit_exceeded` rejection.
- **Loss identities across the archive.** An account loss, a partial loss,
  or a `Lose` disposition whose loss identity an archived loss used is a
  recorded `idempotency_conflict` rejection, found by an archive lookup as
  for a lease identity.
- **Open transfer evidence.** While a transfer is open its transport
  evidence is in `link_history` only and `exact_evidence` is empty; a
  terminal disposition writes the evidence it cites to `exact_evidence`, as
  in 0.18.0, so readers of the acceptance evidence are unchanged.

Upgrading from 0.18.0, for hosts and plugin authors:

- **Pin `=0.19.0`** for `canwu-api` and every extension. Nothing earlier
  loads.
- **A movement host** adds a `DelayLeg` arm to exhaustive matches of
  `MovementOperation` and `hold` (`None`) to struct literals of
  `MovementOrderRecordV1` and `MovementReportDetailV1`; holds a leg under
  way with `DelayLeg` instead of failing and rerouting it; cites the current
  version of every incident evidence record and delivery-attempt record,
  and resubmits with the new version an order refused because its
  delivery-attempt record was revised before it settled; and gives a
  departed leg in a scenario-installed runtime root its scheduled arrival
  as its arrival due.
- **A host that shows its own pending commands** (a "sent, not yet
  applied" line) or deduplicates its adapters by payload reads
  `pending_ingress()` after a seal or a continuation restore, where
  `ingress_log` holds only the retained tail, and keeps only its own items
  (for example those with `cause == None`, which the boundary ledger counts
  as host ingress, or its own request IDs) before it shows anything to a
  player or an agent. A type of the host's own that implements `CanwuRun`
  adds `pending_ingress`.
- **A resource host that settles both legs of an exchange locally**
  (downstream gap G-66): two `AcceptLocal` completions that share one
  handover record cannot hold its lock at once, since a completion lease
  holds it from activation to completion. Settle the second in a further
  boundary at the same simulated instant (a host may settle several
  boundaries at one instant; take the second leg's lease once the first
  acceptance has settled, as each holder's lease cooldown allows), or give
  each leg its own handover record, since the lock is keyed by the exact
  record version. The engine is unchanged, by owner decision.
- **A resource host that lets a custodian book an inflow** queues the single
  step (`enqueue_resource_completion_operation` with
  `ResourceCompletionOperationV1::SingleStepLease`, `expected_participants`
  exactly `{"canwu-resource"}`) whose targets lock the account revision and
  the inflow's evidence record version and whose eligibility envelope is
  bound to that credit:
  `envelope.bound_to(CompletionOperationBindingV1::new(ResourceOperationKind::Credit,
  quantity))`. The custodian then sends the tracked `Credit` with
  `ResourceCreditSourceV1::ExternalInflow(record_version)` and that quantity;
  an unbound lease, or one bound to another kind or quantity, is refused at
  admission. A host that issues leases whose targets could serve another
  operation (an outflow, an inflow, and an account loss with a record cause
  lock the same targets) binds them too, with `with_disposition` for a
  `CompleteTransfer` lease.
- **A resource host that moves an account** finishes or returns the
  transfers that name the account and releases the leases that lock its
  current revision, then calls `enqueue_resource_account_rescope(&mut run,
  due_at, &ResourceRescopeAccountRequestV1 { operation_key, account,
  expected_account_revision, place_scope, evidence })` with the new scope
  (or `None`) and the current version of the record of the move, of a kind
  passed to `ResourcePlugin::new` as adapter evidence; the call refuses
  evidence that is not current. Reservations, demands, and access grants that
  name the account carry over.
- **A resource host or provider that follows a transfer** reads its legs
  and handoffs from `ResourceTransfer::link_history` (in order; `transport`
  is the last link), not from `exact_evidence`, which is empty while the
  transfer is open; an archived transfer carries its history. A provider
  sends an intermediate `AdvanceTransfer` for each later leg or handoff, and
  a part lost on the way as `RecordTransferLoss` under its own lease instead
  of booking the cargo as several transfers; a lease that locks the
  transfer's current revision for a terminal disposition blocks the loss's
  lease, so the host releases it and takes a new one for the revision the
  loss leaves.
- **Resource code to update.** `ResourceCreditSourceV1::ExternalInflow` takes
  a `DomainRecordVersionRef`; exhaustive matches of
  `ResourceOperationRequestV1` and `ResourceOperationKind` add the new
  variants; struct literals of `ResourceTransfer` and
  `EligibilityEnvelopeV1` name the new fields; code that assumed a demand is
  credited with its whole allocation leg reads the fulfillment; a requester
  that lowers a demand asks for no less than its fulfilled, actively
  reserved, and in-flight quantities together.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.19.0; nothing from 0.18.0 loads.

Known limits carried by this release, each stated in its proposal:

- Movement: `CompleteLeg` arrives a held leg at once, before its scheduled
  arrival if the owner or operator says so, as in 0.18.0. Each `DelayLeg`
  schedules one due packet and leaves the packet it supersedes queued until
  that packet's own due time, which can be as late as the time bound
  (`MovementLimitsV1::time_bound_minutes`); until then the stale packet is
  pending ingress like any other (a seal and a continuation checkpoint pin
  it, and `pending_ingress()` lists it), and at its time it wakes a
  boundary, one that would otherwise be empty, where it is skipped without
  a trace. Stale packets are bounded per live execution by its operation
  outcomes (1,024 per command holder and 16,384 per runtime, which also
  bound "any number" of delays), but they accumulate over a long run with
  many holds. Only the latest hold is kept; the reports already published
  keep each earlier one in the owner's and operator's knowledge. A booking
  expiry republishes a detailed report without moving `observed_as_of`. An
  incident whose evidence record, or an order whose delivery-attempt
  record, is revised before it settles is refused; the application cites
  the revision, and the host resubmits the order with it. A movement runtime
  root whose departed leg's arrival due is not its departure plus its
  planned duration, and that holds no hold, is refused at load, so a
  scenario installs a late leg only with its hold
  ([known limits](proposals/movement-delay-leg.md#known-limits)).
- Pending ingress: a trusted-host read of every source (host commands and
  packets, decision ingress, other plugins' internal packets,
  boundary-generated work, calendar and maintenance requests) with its
  payloads, unfiltered, so it must not reach an actor as it is; the host
  selects its own items. There is no lookup by ID or filter by source, so a
  host that needs one record filters the iterator, `O(queue)`, at one
  lookup per record in the retained journal or the pinned map. `CanwuRun`
  gains a required method, so a host type that implements it adds
  `pending_ingress`
  ([known limits](proposals/pending-ingress-read.md#known-limits)).
- Resource: every open transfer lives in the live root, which each boundary
  that settles a resource packet re-encodes. Measured once (JSON encoding of
  `ResourceTransfer`, identities of 20 to 30 characters; not a committed
  benchmark), an open transfer takes 506 bytes with no link, 895 with one,
  and 5,219 with the full sixteen, about 286 bytes a link, so 8,192 open
  transfers (the canonical `max_transfers`) with full histories take about
  43 MB of the live root (4.1 MB without links), inside the 256 MiB state
  cap but re-encoded at every settling boundary; longer identities grow it in
  proportion, and each open transfer also declares up to sixteen
  payload-required versions, up to 131,072 for the root. An allocation pass
  reads every open transfer to count escrow in flight, once a pass. An
  operation key can be taken before its lease exists: a tracked command that
  names a key no lease in the root carries yet is admitted, and its refusal
  at settlement takes the key, so an issuer that expects front-runs chooses
  keys a holder cannot predict or takes the lease before announcing its key.
  A redemption refused when it settles (an adapter packet, a disposition whose
  escrow differs from its binding, a tracked command whose lease changed
  after admission) takes its operation key, and the lease stays active until
  the host releases it. Binding is the issuer's choice except for a tracked
  inflow: an unbound lease for any other operation authorizes whatever its
  targets allow, as in 0.18.0. A transfer does not list its losses; each
  loss names its transfer and `lost` totals them. Partial losses per
  transfer are not capped beyond the escrow, and each takes its own lease
  and leaves five hot terminal records. A demand's closure (each leg, its
  reservation, and the demand: `2 × legs + 1` records) becomes archive
  candidates in one step, so a demand with more than
  `(max_archive_candidates − 1) / 2` legs (127 at the canonical 256, 8,191 at
  the 16,384 maximum) can never close: the operation that ends it is a
  permanent no-room skip (an acceptance, loss, return, or outflow of its last
  transfer, or a consumption in a batch) or a recorded `limit_exceeded` (a
  single consumption, a cancellation, or an expiry); nothing bounds a
  demand's legs below that, and each allocation pass adds at most one per
  source account.
  The link history keeps fourteen in-transit links, so a longer execution's
  later intermediate links are refused and stay in the movement root only;
  the engine checks only "not lower" leg order and does not compare an
  arrival's or a return's link with the current one. A rescope checks its
  evidence's currency and kind, not that the record shows the stock at the
  new place, and a detached `ResourceState::apply_operation` does not read
  rescope evidence. The engine sets no cap on inflow, and conservation
  totals stay global across resources and units (engine finding E-46). Two
  local acceptances on one handover record still cannot settle in one
  boundary (downstream gap G-66, declined)
  ([known limits](proposals/resource-transit-place-and-inflow.md#known-limits)).
- Every limit of the 0.18.0 entry stands; this release fixes none of them.

The hash algorithms are unchanged. The engine version in every checkpoint
hash changes, first-party plugins that take their plugin version from the
crate version report a new one, and the exact engine-version check rejects
0.18.0 saves; retain the 0.18.0 engine to read them.

Version 0.18.0 is a pre-1.0 minor release. Its changes come from the
packages that close the remaining downstream gaps and engine findings of the
0.17.0 runs, each with its own proposal:

- [recurring traversal, edge conditions, and the compiled routing index](proposals/recurring-traversal.md)
  (`canwu-routing`, `canwu-correspondence`);
- [society intergroup relations and settlement cost](proposals/society-intergroup-relations.md)
  (`canwu-society`);
- [law: aggregate caseload, plan records at scale, and bounded bookkeeping](proposals/law-aggregate-caseload.md)
  (`canwu-law`, `canwu-information`);
- [request outcome retention](proposals/request-outcome-retention.md)
  (`canwu-sim`, `canwu-api`);
- [fiscal archive and due-instant cost](proposals/fiscal-archive-and-due-instant-cost.md)
  (`canwu-fiscal`, one read on `canwu-sim` and `canwu-api`);
- [engine load and budget guards](proposals/engine-load-and-budget-guards.md)
  (`canwu-sim`: initial-scenario declarations checked at load, boundary
  ingress without an early refresh, knowledge publication reservations,
  request ID 0 refused at enqueue);
- [resource series scale](proposals/resource-series-scale.md)
  (`canwu-resource`: consumption batches, live buckets, cheaper archive
  commits);
- [reference archive receipts and operation room](proposals/reference-archive-receipts.md)
  (`canwu-force-supply-reference`, `canwu-economy-reference`);
- [production at series scale](proposals/production-series-scale.md)
  (`canwu-production`: scope roots, the batch command, per-root limits,
  residue archives, folded incident receipts);
- [runtime state copies](proposals/runtime-state-copies.md)
  (`canwu-sim`: persistent current state and scheduler, shared journals, a
  constant-time `fork`, a cheaper restore; no byte, hash, or API change);
- [paged restore budget and seal cost](proposals/paged-restore-budget-and-seal-cost.md)
  (`canwu-sim`, `canwu-api`: a host-supplied budget on every paged
  restore, the knowledge ledger paged, the compact body and hot decision
  state chunked, and a seal that hashes each sealed record once; paged
  format 7).

What changed, in one list:

- A route can follow a **recurring departure** pattern
  (`TraversalModel::Recurring`), a host applies **edge conditions**
  (closures and adjustments by departure instant) without rebuilding the
  network, and a compiled **routing index** (`RoutingIndex`) plans a query in
  about a hundredth of the 0.17.0 time. `ROUTING_ALGORITHM_VERSION` is
  `canwu-routing.v2`.
- Society gains **intergroup relations**: directed, typed relations between
  two **cohort classes** in a region, in their own record, revised by a
  public packet; organization relation kinds can be bounded by a vocabulary;
  a settlement writes the society root once; an opt-in **society outcome
  retention** bounds the cohort exchange ledger.
- Law settles **aggregate caseload** reports per jurisdiction and period into
  bounded records with a **clearance rate**; the plan record is written once;
  the stale-proposal check is budgeted; `max_provider_packets` defaults to
  256; an information **delegation ledger** per grant drops expired
  delegations.
- A tracked command request's exact outcome is kept for the run's **request
  outcome retention** (default 30 simulated days); a later request with a
  retired ID is refused as `RequestOutcomeRetired`. Continuation checkpoint
  format 3.
- Fiscal archive helpers take the run and read only the records a commit
  needs; the sealed cut comes from the run (`sealed_evidence_cursor`); the
  due instant allocates a third less and publishes a third of the payload
  (`fiscal_report` schema 6; plugin `0.5.0-experimental`).
- The engine refuses at load an initial-scenario declaration no seal can
  accept, computes the checkpoint hash once per boundary, lets a plugin hold
  a **publication reservation** of every boundary's knowledge budget, and
  refuses request ID 0 at enqueue.
- Resource settles up to 256 consumptions under one lease as a **consumption
  batch**, persists accounts, grants, definitions, and units in **live
  buckets** with a **custodian index**, retires finished leases, halves the
  journal of an archive commit, and refuses a host `Expire` at enqueue.
  `RESOURCE_STATE_FORMAT_VERSION` 4.
- The reference package archive folds acknowledged receipts into a digest
  chain and skips an operation without room instead of failing the boundary;
  both reference roots are format 2.
- Production splits its state into **scope roots** (one `ProductionState`
  per host-chosen scope beside the primary root), settles many operations
  of one holder against one root as a **batch command**
  (`apply_production_batch_v1`), bounds every collection per root with
  `ProductionLimitsV1` fixed by the scenario (canonical 16,384 sites, work
  orders, and executions), and lets nothing a root settles stay for life:
  residues archive, incident receipts fold, rolled-out observation heads
  prune. `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` 3.
- The runtime holds its current state, scheduler, and retained journals in
  persistent, shared structures, so a `fork` and every rollback copy are
  constant-time (53 ms to 0.03 ms at 65,536 records) and a large unsealed
  restore is about a third faster, with every byte, hash, and public
  signature unchanged.
- Every paged restore takes a **restore budget** (`PagedRestoreBudget`)
  that bounds the bytes it assembles from pages, and refuses past it with
  `RestoreBudgetExceeded` before reading a value's chunks; a descriptor
  states its **assembled bytes**. The knowledge ledger is paged as two
  content-addressed maps and the compact body and hot decision state are
  chunked, so no part of a paged checkpoint is limited to one 4 MiB page and
  a world of 4,000 report holders now saves as a paged checkpoint (16,347
  pages, prepared in 89 ms, restored in 244 ms). A seal hashes each sealed
  record once: about 900,000 index entries in 3.3 s instead of 30 to 59 s,
  byte-identical. Paged-checkpoint format 7.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.18.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.18.0"` and the
same version of every extension. Nothing written by 0.17.0 is read by
0.18.0. There is no migration and no decoding of an old shape: the exact
engine-version check refuses every 0.17.0 snapshot, checkpoint journal, paged
checkpoint, continuation checkpoint, replay journal, evidence segment, and
scenario that records its engine version, and several would also be refused
by their format or schema versions (continuation format 3, resource state
format 4 and its `bucket` record kind, legal shard payload format 2,
`fiscal_report` schema 6, the information delegation ledger, the reference
roots' format 2, paged-checkpoint format 7). The formats of a flat full save
(snapshot 9, commitment 6, checkpoint/journal 6) are unchanged, so an old
snapshot or checkpoint journal is refused by its engine version alone. A scenario built with 0.17.0 types is
rebuilt with the 0.18.0 types: a resource root with opening accounts is
installed with `ResourceState::into_records`, a society scenario may author
an intergroup relations record, and a law plan may declare a caseload
profile. Retain the 0.17.0 engine to read 0.17.0 data.

Formats and schemas that change, each deliberately versioned:

| Item | 0.17.0 | 0.18.0 | What changed |
| --- | --- | --- | --- |
| Snapshot, commitment, checkpoint/evidence-journal formats | 9, 6, 6 | 9, 6, 6 | shape unchanged; the engine version in every checkpoint hash changes |
| `PAGED_CHECKPOINT_FORMAT_VERSION` (descriptor, envelope, decision manifest and directory pages) | 6 | 7 | the descriptor gains `assembled_bytes`, the exact charge of an honest restore; the envelope is `{ format_version, body: PagedBytes, domain_records, knowledge: { bodies?, holders? }, decision_manifest_page_id }`: the compact checkpoint body is no longer embedded but named as 1 MiB chunk pages (`PagedBytes { bytes, chunks }`), the knowledge ledger leaves the envelope and is paged as two Patricia maps under `canwu.paged-checkpoint.knowledge.bodies.v1` (key the canonical JSON of the body ID, value the body) and `canwu.paged-checkpoint.knowledge.holders.v1` (key the holder, value `{ holder, next_local, entries }`), one leaf per body and per holder ledger, with the record store's codec (`raw-canonical-v2`), chunking, and load checks; the decision manifest's `hot_state` is `PagedBytes` in place of `hot_page_id`; no part of a paged checkpoint is limited to one page. The evidence segment, its archive index, every receipt, the continuation checkpoint, and every hash are unchanged |
| `CONTINUATION_CHECKPOINT_FORMAT_VERSION` | 2 | 3 | `RequestIndex` gains `retired_commands: Vec<RetiredRequestRange>` (canonical, sorted, disjoint, non-adjacent inclusive ranges of retired request IDs); `commands` holds only outcomes not retired at the checkpoint's `now`, and `queued_commands` no receipt of a retired request; the restore refuses non-canonical ranges, a kept outcome, receipt, or unadmitted attempt inside a range, an outcome outside the retention, and a pending command request whose receipt is missing or whose ID is retired; the hash domain stays `canwu.continuation-checkpoint.v1` |
| `RunConfiguration` | — | — | `request_outcome_retention: SimDuration`, default 30 days, 0 to 366 days, omitted from the wire at the default, so a default configuration's semantic hash is unchanged; `RUN_CONFIGURATION_FORMAT_VERSION` stays 2 |
| `PluginDescriptor` | — | — | `knowledge_publication_reservation: Option<KnowledgePublicationReservation>`, omitted when absent, so every existing descriptor's bytes and hash are unchanged; a run restores and replays only with a plugin that declares the same reservation |
| `ROUTING_ALGORITHM_VERSION` | `canwu-routing.v1` | `canwu-routing.v2` | routes, costs, and refusals are those of v1 for every valid network whose arrival times are representable; `RoutePlan` gains `edge_conditions_digest: Option<String>` (skipped in JSON when `None`); `PlanningSnapshot::digest` is composed from the cut, the versions, and the new `RoutingNetwork::digest`, so snapshot and plan digests differ from 0.17.0; `TraversalModel` gains `Recurring { period, offsets, duration }` |
| `canwu-correspondence` plugin | — | — | `SEMANTIC_HASH` and the `routing_connection` knowledge schema hash change (its records hold v2 plans and composed snapshot digests; the payload accepts `{"type": "recurring", ...}`); the schema id stays at version 1 |
| Society root `canwu.society:state` | schema 2 | schema 2 | gains the optional `relation_vocabulary`, omitted while empty, so a root without one encodes byte for byte as before |
| Society relations record | none | `canwu.society:intergroup-relations`, schema 1 | `IntergroupRelations { schema_version, kinds, edges }`, at most `MAX_INTERGROUP_RELATIONS` (4,096) edges; exists only when a scenario authors it or a revision creates it; binds no record references |
| `canwu-society` plugin descriptor | — | — | loses the systems `evaluate-mobilization-candidates`, `aggregate-social-state`, and `materialize-society-projections`; gains `intake-intergroup-relations` (phase 7, event-driven), the public ingress `intergroup_relation_revision_v1`, the event `society_intergroup_relation_rejected_v1`, and the relations record schema; `intake-cohort-transfers` reads the ledger; the four pairs of transfer settlement mode and outcome retention have their own semantic hashes, all new |
| `LEGAL_SHARD_PAYLOAD_FORMAT_VERSION` | 1 | 2 | the plan record holds only the compiled plan, its hash, and its budgets, declares no evidence, and is written once; the ledger counters move to the coordinator shard and the identity-evidence declaration to the directory; order and jurisdiction shards and their archive heads are created when they first hold something; `LegalRuntime` serializes without `plan` |
| Legal caseload records | none | `LEGAL_CASELOAD_FORMAT_VERSION` 1 | `canwu.law` `caseload_head` and `caseload_period` (`law_record_schemas` returns six schemas; the two new ones declare no evidence); a plan without a caseload profile keeps its encoding and hash |
| `LawBudgets::max_provider_packets` | default 4,096 | default 256 (`DEFAULT_PROVIDER_PACKETS`) | the default changes every compiled plan's content hash; `LAW_SEMANTIC_HASH` changes |
| Information `delegated_authority` record | create-only, one per delegation command | `Versioned`, one per command grant | payload `DelegatedAuthorityLedgerPayload { format_version, authority_grant, delegations, expiring }` (`DELEGATED_AUTHORITY_LEDGER_FORMAT_VERSION` 1) at `delegated_authority_reference(grant)`; the plugin semantic hash changes |
| `fiscal_report` knowledge schema | 5 | 6 | a part lists its rows' institutions once in an `institutions` table and encodes each row and fact as an array; version 5 is no longer registered, so a scenario whose knowledge carries one is refused; the summary, the lines, and the part digests are unchanged |
| `canwu-fiscal` plugin | `0.4.0-experimental` | `0.5.0-experimental` | a new semantic hash; `FISCAL_RUNTIME_SCHEMA_VERSION` stays 6 and every fiscal record format is unchanged |
| `RESOURCE_STATE_FORMAT_VERSION` | 3 | 4 | the state gains `live` (a `ResourceLiveLedgerV1` counting what the live root no longer holds) and `custodian_accounts`; `ResourceConsumption` gains `fulfillment`; the live root `resource:runtime:v1` holds no account, access grant, definition, unit revision, or custodian index; the encoded limits name `max_batch_items_per_boundary` instead of `max_mutations_per_boundary`; the adapter ingress accepts `ConsumeBatch`, the skip reason `boundary_budget` is new, and the deferred packet may wrap an adapter packet; `RESOURCE_SEMANTIC_HASH` changes |
| Resource bucket record | `canwu.resource` `hot-terminal` (`ResourceHotTerminalBucketRecord`) | `canwu.resource` `bucket` (`ResourceBucketRecord`) | one record kind for both bucket families: `ResourceHotTerminalBucketV1` under `resource:hot-terminal:{n}` and the new `ResourceLiveBucketV1` (`RESOURCE_LIVE_BUCKET_FORMAT_VERSION` 1, entries in ascending key order) under `resource:live:{n}`; a hot bucket holds about two records (`RESOURCE_HOT_TERMINAL_RECORDS_PER_BUCKET`), so the bucket count is half the candidate budget rounded up to a power of two and records land in other buckets than in 0.17.0; the byte cap counts the live entries through the ledger |
| `ForceSupplyStateV1`, `EconomyReferenceStateV1` | 1 (economy), unversioned (force) | 2 (`FORCE_FORMAT_VERSION`, new; `ECONOMY_FORMAT_VERSION`) | each root gains the required `archive_receipt_chain: PackageArchiveReceiptChainV1 { issued, folded, digest }`; `FORCE_SUPPLY_SEMANTIC_HASH` and `ECONOMY_SEMANTIC_HASH` change, and each apply system declares an `operation_skipped` event; archive objects, lookup pages, and the commit and acknowledgement packets keep their shape |
| Production roots | one root `canwu.production:runtime` | the primary root and one scope root `canwu.production:runtime:scope:{scope}` per scope | `ProductionState` gains `scope` (absent on the primary root, whose encoding is otherwise unchanged), `limits` (`ProductionLimitsV1`, `Default` is `canonical()`, validated against `maximum()`), and `incident_history` (`ProductionIncidentHistoryV1 { folded_receipts, digest }`, a hash chain of folded incident receipts); `ProductionLimitsV1` replaces `max_mutations_per_boundary` with `max_batch_items` and `max_operations_per_boundary`, adds `max_observation_rollover`, and drops `max_incident_receipts`; the new record kind `canwu.production` `boundary-activity` (`ProductionBoundaryActivityV1`, written by the lifecycle system and trusted only as the settling boundary wrote it); every packet carries a `scope` member; a scope root's lease and output keys begin with `{scope}/` and the primary root's hold no `/` |
| `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` | 2 | 3 | blobs gain `residue_records` (`ProductionResidueArchiveRecordV1`: ended work orders, ended leases that bound no execution, unclaimed outcomes); the archive key gains `WorkOrder`, `CompletionLease`, and `OperationOutcome`; archived executions gain `decision_receipts`; directories and the head gain `archived_residue_count`; maintenance receipts gain `archived_residues` and `duplicate_settlements` (one receipt per handle for repeated stale settlements); prepared batches and commits gain `scope` and `selected_residues`; the archive source root domain is `canwu.production.archive-source-root.v2` and commits to the scope; `ProductionArchiveIngressReceiptV1` gains `scope`; the incident operation key names the root record |
| `canwu-production` plugin | — | — | `PRODUCTION_SEMANTIC_HASH` changes (BLAKE3 of the string recorded in the proposal); the new packet `production_batch_v1`, the new event `canwu.production.batch_settled.v1`, and the activity record schema are registered; `MAX_HOT_RECEIPTS` is removed |
| Engine state copies | — | — | no snapshot, checkpoint, journal, hash, or replay input changes: the world-scale snapshot is byte-identical before and after ([runtime state copies](proposals/runtime-state-copies.md)) |

Semantic identities that differ from 0.17.0: `canwu-society` (four hashes,
one per pair of transfer settlement mode and society outcome retention),
`canwu-law`, `canwu-information`, `canwu-correspondence`, `canwu-fiscal`
(version and hash), `canwu-resource`, the `canwu-force-supply-reference` and
`canwu-economy-reference` plugins, and `canwu-production`. `canwu-military`,
`canwu-movement`, `canwu-technology`,
and `canwu-culture` keep their semantic hash constants. As with any version
change, the engine version in every checkpoint hash changes and first-party
plugins that take their plugin version from the crate version report a new
one.

New and changed public contracts, by crate:

- `canwu-routing`, re-exported by `canwu-api`:
  - `TraversalModel::Recurring { period, offsets, duration }`: departures at
    `EPOCH + k × period + offset` for every integer `k` and every offset,
    each of `duration`; `period > 0`, `duration > 0`, 1 to
    `MAX_RECURRING_OFFSETS` (4,096) strictly increasing offsets in `[0,
    period)`, refused as `InvalidNetwork`. Source-incompatible for
    exhaustive matches. `TraversalModel::next_departure(at)` is public: the
    earliest departure at or after `at` and its duration, `O(log n)` for
    every scheduled model.
  - `EdgeConditionSet::new(overlays)` over `EdgeConditionOverlay { id:
    EdgeConditionRef, connection, window_from, window_until, effect }` with
    `EdgeConditionEffect::Closed` or `Adjusted { duration_per_mille,
    resource_cost_per_mille, risk_per_mille }`; at most `MAX_EDGE_CONDITIONS`
    (65,536) overlays and `MAX_EDGE_CONDITIONS_PER_CONNECTION` (1,024) per
    connection, unique ids, no overlapping adjustments on one connection,
    `duration_per_mille` 1 to `MAX_CONDITION_PER_MILLE` (1,000,000); refused
    as `RoutingError::InvalidConditions`, a new variant. An overlay naming a
    connection the queried network lacks has no effect.
  - `RoutingIndex`: `new(snapshot)`, `reobserve(topology_version,
    timetable_version, observer, observed_at, valid_until, knowledge_cut)`
    (another revision than the index's is refused as `InvalidSnapshot`),
    `plan_route`, `plan_route_with_conditions`, `unmatched_conditions`,
    `digest`, `network_digest`, `network`, the cut accessors, and
    `to_snapshot`; `Send + Sync`, cheap to clone. `RoutingNetwork::digest`
    and `RoutingCache::index_key(index, conditions, request)` are new.
    Additive.
  - `plan_route` keeps its signature; it compiles a borrowed index per call
    and now refuses a hand-assembled network that `RoutingNetwork::new`
    refuses (`InvalidNetwork`). `RoutePlan.edge_conditions_digest` is new
    (struct literals name it).
- `canwu-correspondence`: no public type changes; plans with plain
  `plan_route`; `SEMANTIC_HASH` and the `routing_connection` schema hash are
  BLAKE3 of the strings recorded in the proposal.
- `canwu-society`:
  - `CohortClass { dimension, value }` (authored text of at most
    `MAX_COHORT_CLASS_TEXT_BYTES`, 4,096 bytes); `IntergroupRelationEdge {
    id, kind, source_class, target_class, region, acceptance_per_mille,
    tension_per_mille, trust_per_mille, evidence, revision, revised_by,
    revised_at }`; `IntergroupRelations { kinds, edges }` with
    `into_record`; `IntergroupRelationsRecord`;
    `intergroup_relations_reference()`; `load_intergroup_relations(&canwu)`;
    `IntergroupRelationRevisionV1 { changes }` with
    `IntergroupRelationChange` (the edge in full, with `expected_revision`:
    zero to create it, otherwise its current revision) for the public
    ingress `intergroup_relation_revision_v1` (1 to
    `MAX_INTERGROUP_RELATION_CHANGES`, 1,024, changes in ascending ID order);
    `MAX_INTERGROUP_RELATIONS` (4,096), `MAX_INTERGROUP_RELATION_EVIDENCE`
    (16), and the other `INTERGROUP_RELATION_*` constants;
    `SocietyState::cohort_classes()`. Additive.
  - `SocietyState::relation_vocabulary: BTreeSet<String>` (struct literals
    name it); while empty any canonical identifier is admitted as an
    organization relation kind.
  - `OutcomeRetention::{Keep, LatestSettlement}` (default `Keep`),
    `SocietyPlugin::with_outcome_retention` and `outcome_retention()`;
    `SocietyPlugin` gains a private field, so it is built through its
    constructors. The retention is plugin identity, like the cadence and the
    transfer settlement mode.
- `canwu-law`:
  - `LegalDefinition::caseload: Option<CaseloadProfileDefinition>` and
    `CompiledLawPlan::caseload` (struct literals add `caseload: None`;
    `CompiledLawPlan` implements `Default`). `CaseloadProfileDefinition {
    case_classes, review_levels, retained_periods, max_reports_per_boundary
    }` with `new`, `max_period_record_bytes`, and `max_state_bytes`; the
    profile compiles only if its records' widest encoding fits
    `MAX_CASELOAD_STATE_BYTES` (256 MiB). `CaseloadIntakeReport`,
    `CaseloadPeriod`, `CaseloadStock`, `CaseloadReviewFlow`,
    `CaseloadReviewQueue`, `AggregateCaseloadRecord` (with `clearance_bp:
    Option<u32>`), `LegalCaseloadHead`, `LegalCaseloadState`,
    `CaseloadRefusalReason` (fourteen stable codes), the record wrappers
    `LegalCaseloadHeadRecord` and `LegalCaseloadPeriodRecord`,
    `caseload_head_record_id`, `caseload_period_record_id`,
    `legal_caseload_head_reference`, `legal_caseload_period_reference`,
    `enqueue_caseload_intake(run, reports)` (`LAW_CASELOAD_INGRESS`,
    `caseload_intake_v1`), `load_legal_caseload(run, plan, jurisdiction)`,
    `LAW_CASELOAD_HEAD`, `LAW_CASELOAD_PERIOD`,
    `LAW_CASELOAD_REJECTED_EVENT` (`canwu.law.caseload_rejected.v1`),
    `LEGAL_CASELOAD_FORMAT_VERSION`, `MAX_CASELOAD_CLASSES` (64),
    `MAX_CASELOAD_REVIEW_LEVELS` (16), `MAX_CASELOAD_RETAINED_PERIODS`
    (120), `MAX_CASELOAD_REPORTS_PER_BOUNDARY` (16,384),
    `MAX_CASELOAD_EVIDENCE_PER_REPORT` (16), `MAX_CASELOAD_EVIDENCE_BYTES`
    (2,048). Additive.
  - `LawBudgets::max_provider_packets` defaults to `DEFAULT_PROVIDER_PACKETS`
    (256). `LegalRuntime`'s serialized form omits `plan`, and
    `LegalRuntime::from_state` sets it from the plan it is given.
    Source-incompatible for code that read the plan from the runtime's JSON.
- `canwu-information`: `DelegatedAuthorityLedgerPayload { format_version,
  authority_grant, delegations, expiring }`, `DelegationExpiry {
  expires_at, command }`, `DELEGATED_AUTHORITY_LEDGER_FORMAT_VERSION`;
  `delegated_authority_reference(authority_grant)` takes only the grant, and
  `DelegatedAuthority`'s payload is the ledger. Source-incompatible.
- `canwu-sim`, re-exported by `canwu-api`:
  - `RunConfiguration::request_outcome_retention`,
    `RunConfiguration::with_request_outcome_retention(SimDuration)`,
    `RunConfigurationSnapshot::request_outcome_retention()`,
    `DEFAULT_REQUEST_OUTCOME_RETENTION` (30 days),
    `MAX_REQUEST_OUTCOME_RETENTION` (366 days); validation refuses a longer
    retention. `ErrorCode::RequestOutcomeRetired`
    (`"request_outcome_retired"`): `process_command` returns it as a
    `CommandOutcome::Rejected` with `attempt_id: None`, `enqueue_command` and
    `enqueue_decision` as `Err`. `RetiredRequestRange { first, last }` and
    `RequestIndex::retired_commands`. `CONTINUATION_CHECKPOINT_FORMAT_VERSION`
    3. Additive, except for `ErrorCode` matches (the enum is
    `#[non_exhaustive]`).
  - `Simulation::sealed_evidence_cursor()` and
    `CompactedSimulation::sealed_evidence_cursor()` return the cut through
    the evidence the run no longer retains: the end of its last sealed
    segment, or the settled cut of the continuation checkpoint it was
    restored from; `None` while the run retains all its evidence (it never
    sealed, or it was restored with its whole journal). Additive.
  - `KnowledgePublicationReservation { records, holder_entries,
    payload_bytes }`, `PluginRegistrar::reserve_knowledge_publication`, and
    `KnowledgeReservedPlugin::new(&plugin, reservation)`, which registers a
    plugin and reserves for it; `PluginDescriptor::knowledge_publication_reservation`
    (struct literals name it). Registration refuses, with
    `InvalidPluginRegistration`, an empty reservation, a second one, a
    reservation of a plugin with no knowledge-writing boundary system, and
    reservations that together exceed `KnowledgeLimitsV1::CURRENT`'s
    per-boundary bounds; restore refuses such descriptors with
    `InvalidSnapshot` and another reservation with `PluginManifestMismatch`.
    `knowledge_publication_budget()` keeps its signature and now excludes
    every other held reservation's unspent share. Additive, except for the
    descriptor literal.
  - `register_plugin` refuses with `InvalidDomainRecord` an initial-scenario
    record of the plugin whose payload-required continuation or identity
    dependencies name an initial-scenario version, its own version, or are
    malformed, and every restore refuses such a record with
    `InvalidSnapshot`; the seal's per-record checks and the load share one
    function.
  - `enqueue_command` refuses request ID 0 with `InvalidPayload`, as
    admission does; it queues nothing.
  - Boundary-generated ingress (`ScheduleIngress`, `SchedulePluginIngress`,
    `CancelPluginIngress`, boundary-generated decisions) no longer refreshes
    the checkpoint hash mid-boundary. No public change; the checkpoint
    hash, state hash, and boundary hash after the boundary are unchanged.
  - Runtime state copies: no public type, signature, or accessor changes.
    `SimulationView::person` and `army` still return `Option<&Person>` and
    `Option<&Army>`, `person_availabilities` still yields references, and the
    journal accessors (`events()`, `boundaries()`, and the rest) still
    return slices. Internally the current state and the scheduler are
    persistent `im` collections with rewritten heap values in an `Arc`, the
    retained journals are `SharedJournal<T>` (an `Arc<Vec<T>>` copied on
    first change), the command-history index is persistent, and the bound
    initial scenario is shared; every rollback copy and `fork` share them.
- `canwu-api`:
  - `Canwu::sealed_evidence_cursor()`, `CompactedCanwu::sealed_evidence_cursor()`,
    and the required method `CanwuRun::sealed_evidence_cursor`; a type
    outside the workspace that implements `CanwuRun` adds it.
    Source-incompatible for such implementations only.
  - `Canwu::from_paged_checkpoint_and_journal` and
    `from_paged_checkpoint_and_journal_with_plugins`, and the same two on
    `CompactedCanwu`, take a new last parameter `budget: PagedRestoreBudget`
    (on `canwu-sim`: `Simulation::from_paged_checkpoint`,
    `from_paged_checkpoint_and_journal(_with_plugins)`,
    `from_portable_paged_checkpoint`,
    `CompactedSimulation::from_paged_checkpoint_and_journal(_with_plugins)`,
    and `PersistentDomainRecordStore::from_state_pages`).
    `PagedRestoreBudget { max_assembled_bytes: u64 }` with `new`,
    `DEFAULT` (2 GiB, also `Default`), and
    `PagedSimulationCheckpoint::assembled_bytes` are new;
    `ErrorCode::RestoreBudgetExceeded` (`restore_budget_exceeded`) is a
    new code. Source-incompatible for every paged restore call.
  - Re-exports the new routing items, `PagedRestoreBudget`, `RetiredRequestRange`, the two
    retention constants, `KnowledgePublicationReservation`, and
    `KnowledgeReservedPlugin`.
- `canwu-fiscal`:
  - `prepare_fiscal_archive(run, book_limit, store)` is a free function
    taking any `CanwuRun`; `FiscalState::prepare_fiscal_archive` is gone.
    `enqueue_fiscal_archive(run, prepared, store)` loses its `sealed_cut`
    argument and re-derives the batch from the run;
    `finalize_fiscal_archive_retention(run, store, receipt)` keeps its
    signature and decodes the archive head alone. The refusal of a book
    citing a version established after the run's sealed cut
    (`FiscalArchiveError::UnsealedCitations`) now reads the cut from
    `sealed_evidence_cursor`. Source-incompatible.
  - `FiscalReportPart` keeps its fields and decodes the version-6 form;
    `FiscalReportRow` on its own keeps its object form; `assemble_fiscal_reports`
    fails to decode a part whose institution table lacks an institution a
    row names, in a host read only.
  - The plugin is `0.5.0-experimental`.
- `canwu-resource`:
  - `ResourceConsumptionBatchRequestV1` (1 to 256 items beside one consumer
    evidence, one instant, and one completion certificate;
    `ResourceOperationRequestV1::ConsumeBatch`,
    `ResourceOperationKind::ConsumeBatch`) with `item_operation_key` and
    `locked_targets`; `ResourceConsumptionBatchItemV1`;
    `MAX_RESOURCE_CONSUMPTION_BATCH_ITEMS` (256);
    `resource_consumption_batch_item_key(batch key, index)`
    (`RESOURCE_CONSUMPTION_BATCH_ITEM_KEY_PREFIX`);
    `RESOURCE_CONSUMPTION_BATCH_ITEM_RECORDS` (6),
    `RESOURCE_CONSUMPTION_BATCH_RECORDS` (2);
    `ResourceState::consumption_batch_can_fit(items)`;
    `ResourceIngressSkipReasonV1::BoundaryBudget`. New variants of
    exhaustive enums: source-incompatible for exhaustive matches.
  - `ResourceLiveRecordKeyV1`, `ResourceCustodianAccountsV1`,
    `ResourceLivePayloadV1`, `ResourceLiveEntryV1`, `ResourceLiveBucketV1`,
    `ResourceLiveLedgerV1`, `RESOURCE_LIVE_BUCKET_FORMAT_VERSION`,
    `RESOURCE_HOT_TERMINAL_RECORDS_PER_BUCKET` (2),
    `RESOURCE_LIVE_RECORDS_PER_BUCKET` (4), `resource_live_bucket_reference`,
    `resource_live_bucket_count`, `resource_live_bucket`;
    `ResourceBucketRecord` replaces `ResourceHotTerminalBucketRecord`;
    `ResourceRootReader::attach_live(keys)` and
    `attach_custodian_accounts(holder)`; `ResourceState::{live,
    custodian_accounts}` (fields) and `ResourceState::{live_records_attached,
    account_count, access_grant_count, definition_count, unit_count,
    total_account_balance, refresh_custodian_index}`;
    `ResourceConsumption::fulfillment`. Struct literals of `ResourceState`
    and `ResourceConsumption` break; a fixture that inserts accounts into
    `ResourceState::accounts` directly calls `refresh_custodian_index`.
  - `ResourceLimitsV1`: `max_mutations_per_boundary` is
    `max_batch_items_per_boundary` and is enforced (canonical
    `CANONICAL_BATCH_ITEMS_PER_BOUNDARY`, 32; hard
    `MAX_BATCH_ITEMS_PER_BOUNDARY`, 2,048); `max_definitions` and
    `max_unit_revisions` may be 16,384 (`MAX_DEFINITIONS`);
    `MAX_RESOURCE_ACCESS_GRANTS` is 16,384; `max_allocation_candidates` and
    `max_dirty_demands` keep their canonical 2,048 with a hard maximum of
    16,384 (`MAX_ALLOCATION_CANDIDATES`); `max_accounts` keeps 8,192
    canonical and 262,144 hard. Source-incompatible for struct literals and
    for code that read the renamed field.
  - `ResourceState::into_record` refuses a root holding accounts, grants,
    definitions, units, or a custodian index, as it refused hot terminal
    records; `into_records` is the authoring path. A live root decoded
    directly (`ResourceRuntimeRecord`) holds no accounts, so a reader
    attaches what it reads. Validation refuses an account missing from its
    custodian's index and a consumption naming another fulfillment.
  - `enqueue_resource_completion_operation` refuses `Expire` and
    `ExpireExternalParticipants`; `enqueue_resource_completion_expiry_tick`
    is the host's way to expire grants.
  - `resource_completion_status`, `resource_completion_certificate`, and
    `resource_completion_grant` no longer find a finished lease.
- `canwu-force-supply-reference` and `canwu-economy-reference` (not
  published): `PackageArchiveReceiptChainV1` (with `fold`),
  `validate_package_archive_maintenance`,
  `settle_package_archive_acknowledgement`,
  `package_archive_finalization`, `PackageRootShortageV1`
  (`archive_backlog`, `root_limit`), `PackageOperationSkipV1`,
  `PACKAGE_MAINTENANCE_STATE_BYTE_RESERVE` (128 KiB),
  `MIN_PACKAGE_STATE_BYTES` (512 KiB), `package_operation_state_bytes`,
  `FORCE_FORMAT_VERSION`, `FORCE_OPERATION_SKIPPED_EVENT`
  (`canwu.force-supply.operation_skipped.v1`),
  `ECONOMY_OPERATION_SKIPPED_EVENT`
  (`canwu.economy-reference.operation_skipped.v1`), `force_operation_skip`,
  `economy_operation_skip`, `force_operation_outcome`,
  `economy_operation_outcome` (a settled outcome, hot or archived),
  `encoded_len` and `outcome_room_shortage` on both states,
  `EconomyReferenceStateV1::exceeded_record_cap`.
  `MAX_PACKAGE_ARCHIVE_MAINTENANCE_RECEIPTS` is 64 (was 8,192) and bounds
  unacknowledged receipts; both limits validators refuse `max_state_bytes`
  below `MIN_PACKAGE_STATE_BYTES`; `prepare_economy_archive` takes `force:
  Option<&ForceSupplyStateV1>`; `finalize_force_archive_retention` and
  `finalize_economy_archive_retention` return `Option<IngressReceipt>`
  (`None` once the acknowledgement settled). The force-supply settlement of
  a resource outcome attaches the outcome, the consumption (whose closure
  brings its fulfillment and account), the transfer, the participant, and
  the destination account by identity instead of reading the whole resource
  root.
- `canwu-production`:
  - New: `ProductionScopeId`, `production_scope_runtime_reference(scope)`,
    `production_root_reference`, `production_root_scope`,
    `ProductionState::runtime_reference`, `production_root_state`,
    `ProductionBatchEnvelopeV1 { holder, scope, expected_runtime_revision:
    Option<u64>, items }` with `ProductionBatchItemV1 { operation_id,
    operation }`, `PRODUCTION_BATCH_COMMAND` (`apply_production_batch_v1`)
    and `production_batch_command_descriptor`,
    `ProductionBoundaryActivityRecord`, `ProductionBoundaryActivityV1`,
    `ProductionRootActivityV1`, `production_boundary_activity_reference`,
    `PRODUCTION_BOUNDARY_ACTIVITY_ID`, `ProductionIncidentHistoryV1`,
    `ProductionResidueArchiveRecordV1`, `ProductionResidueBodyV1`,
    `ProductionCompletionLeaseArchiveV1`, `ProductionLimitsV1::maximum` and
    `validate`, `ProductionState::residue_archive_candidates`,
    `production_root_names_key`, and the `_in_scope` / `_in_root` variants
    of the completion and continuation enqueue helpers,
    `production_report`, `production_observation_witness`, and
    `degraded_facility_decision_ticket`. Additive.
  - Changed: `ProductionState` gains `scope`, `limits`, and
    `incident_history`; `ProductionLimitsV1` replaces
    `max_mutations_per_boundary` with `max_batch_items` (items one batch
    carries; canonical 1,024, maximum 4,096) and
    `max_operations_per_boundary` (operations and batch items a root records
    outcomes for in one boundary; canonical 4,096, maximum 65,536;
    `max_batch_items` above it is refused), adds `max_observation_rollover`
    (canonical 8,192), and drops `max_incident_receipts`; the canonical
    values rise to 16,384 sites, facilities, work orders, executions, and
    capacity allocations (maxima 65,536), 32,768 operation outcomes
    (maximum 131,072), and 16,384 observation heads, dirty entries, and
    archive-due entries (maxima 262,144 heads, 65,536 dirty and archive-due
    entries); `MAX_HOT_RECEIPTS` is removed;
    `acknowledge_production_archive_retention` returns whether it changed
    the root; `ProductionCommandEnvelope` gains `scope`; the archive key,
    blob, directory, head, receipt, batch, and commit shapes change as the
    table above says. Source-incompatible for struct literals and for code
    that read the removed limits.
  - Behaviour: every bound is a recorded rejection or a refusal with a
    trace; a command naming no installed root is a recorded command
    rejection (`InvalidPayload`), as is malformed content, a non-canonical
    payload (an explicit `null` or unknown member), and a degraded-facility
    choice without its persisted decision; a lease or output key without its
    root's scope prefix is a recorded rejection.

The source-incompatible changes are the new enum variants (`TraversalModel`,
`RoutingError`, `ResourceOperationRequestV1`, `ResourceOperationKind`,
`ResourceIngressSkipReasonV1`, `ErrorCode`), the new struct fields
(`RoutePlan`, `SocietyState`, `LegalDefinition`, `PluginDescriptor`,
`ResourceState`, `ResourceConsumption`, `ResourceLimitsV1`), the renamed
resource limit and bucket record, the fiscal archive helpers, the required
`CanwuRun` method, the information delegation payload, and the reference
helpers. The release is therefore a minor version.

Version 0.18.0 also changes these behaviours, which are visible to existing
code and runs:

- **Routing.** A departure slot whose arrival overflows the time range makes
  the connection unusable from that time instead of falling through to the
  next slot. `plan_route` and `RoutingIndex::new` refuse a hand-assembled
  network that `RoutingNetwork::new` refuses, where 0.17.0 planned over it.
  Conditions apply by departure instant: a traveller waits out a closure
  for the first departure at or after its end, and an adjustment scales the
  duration and resource cost of a departure inside its window, rounded up,
  and replaces its risk when given. Plans, costs, and refusals are otherwise
  those of 0.17.0 (checked on 40,000 random networks, and by the review on
  200,000). A correspondence carrier's `routing_connection` knowledge now
  accepts a recurring traversal; a malformed one still fails the boundary as
  `InvalidDomainRecord`.
- **Society settles in one write.** The phase-7 settlement materializes the
  derived views its changes cleared (mobilization candidates, aggregates,
  and the projections of observers whose estimates changed) before it writes,
  and the phase-10, -12, and -13 systems are gone, so a settlement journals
  one root record change, summarized "Settled society", where it journaled
  up to four. The committed root is byte for byte the root the four systems
  committed; only record versions and the number of record changes differ. A
  system of another plugin that reads the root in phases 8 to 13 of a
  settling boundary reads the derived views materialized, where it read
  them cleared. Rebases and transfers touch only their cohorts'
  distributions and the root is validated once before the write; the
  pending transfer record no longer holds transfers settled before the
  boundary that queues the next one.
- **Intergroup relations.** `intergroup_relation_revision_v1` applies in
  phase 7 of the boundary that admits it, each packet as a whole or not at
  all; every refusal (`malformed_payload`, `stale_revision`,
  `identity_conflict`, `unknown_kind`, `unknown_class`, `unknown_region`,
  `relations_full`) is one `society_intergroup_relation_rejected_v1` event
  and the boundary commits. A region is an identifier checked when an edge
  is created, not a record reference, so its owner can still retire or
  delete it; an edge is never removed. The settlement neither reads nor
  writes the relations. Run creation and restore check every class an edge
  names against the root's cohorts.
- **Society outcome retention.** Under `LatestSettlement` a settlement that
  records rebase or lifecycle delta outcomes first drops those recorded at
  an earlier time; transfer outcomes and pressure revision outcomes are kept
  under both retentions. The default `Keep` is the 0.17.0 behaviour.
- **Aggregate caseload.** A `caseload_intake_v1` packet's reports settle in
  phase 7 into one head and a fixed ring of `retained_periods` period
  records per jurisdiction (the period with ordinal `n` in slot `(n − 1) mod
  retained_periods`). Periods are contiguous, stocks are conserved, an exact
  repeat of the newest period is already settled and decided before its
  evidence is checked, every refused report changes nothing and is one
  `canwu.law.caseload_rejected.v1` event with a stable code, and a packet
  that does not decode, that the plan has no profile for, or that carries
  more reports than `max_reports_per_boundary` is refused whole with
  `canwu.law.ingress_rejected.v1`. The records declare no evidence, never
  load the legal runtime, and do not count toward the legal state budget.
- **Law plan record and provider index.** The plan record is written once
  and a law boundary decodes the plan once, by reference. The stale-proposal
  pass checks at most `max_mutations_per_boundary` dirty procedures in
  procedure-ID order and settlement defers the rest to a continuation
  boundary at the same time, so no procedure is advanced at a boundary that
  did not check it. The provider index keeps the newest 256 packets by
  default and forgets the lowest ingress ID first: a citation of a forgotten
  packet is refused with `canwu.law.ingress_rejected.v1`, also within one
  boundary that admits more provider packets than the index keeps.
- **Delegation expiry.** The lifecycle system removes, at every boundary it
  already runs, every delegation whose `expires_at` is at or before the
  boundary time, and does not record a claim already expired at admission.
  A delegation whose `expires_at` has come authorizes nothing even before it
  is removed: an interpretation admitted at or after `expires_at` is
  refused with `invalid_authority` even when it is dated inside the
  delegation window. A claim without `expires_at` stays for the run.
- **Late retries.** An exact retry of a tracked command request is answered
  with its original outcome or receipt while its attempt is inside the
  run's request outcome retention (default 30 simulated days after the
  attempt); after that it, and any other request with the ID, is refused
  with `RequestOutcomeRetired`, without an attempt, a revision, or an
  event. A retired ID stays used for the life of the run. A request with no
  attempt (a queued command still pending) is never retired. The rule is
  pure simulated time, so an unsealed run, a sealed run, a
  continuation-restored run, and an exact replay answer alike and write
  byte-identical continuation checkpoints; a seal only moves retired
  outcomes into the canonical ID ranges. A retired request cites no
  evidence dependency, so the dependency list, the kept archive receipts,
  and the provenance facts stay at one window's size. No authoritative
  state, hash, or journal changes.
- **Fiscal archive helpers.** `prepare_fiscal_archive` reads the root and
  the archive head, walks every ledger only far enough to see whether it
  holds a closed book, and decodes only the ledgers that hold the first
  `book_limit` closed books in (scope, cycle) order and their offices; it
  refuses `Backpressure` before it reads any ledger. The selection is the
  one the whole state would make. The sealed cut is the run's own, so a
  host cannot pass a wrong one; a run that retains all its evidence (every
  `Canwu`, a `CompactedCanwu` that never sealed, a run restored with its
  whole journal until its next seal) refuses nothing, so a host that wants
  every archived citation inside a sealed segment **seals at each save**,
  before it writes a continuation checkpoint.
- **Fiscal due instant.** The report system reads a book's figures without
  decoding the whole ledger, reads the ledger version a scope row cites for
  that row alone, copies each observer once, and encodes a part compactly.
  Report contents, lines, and part digests are unchanged, so nothing is
  republished because of the change; the publication budget charges less
  per part.
- **Initial declarations checked at load.** A scenario or save whose
  initial records declare evidence no seal can accept is refused at
  creation (`InvalidDomainRecord`) or restore (`InvalidSnapshot`) instead of
  starting a run that can never seal or write a continuation checkpoint. An
  initial record that names evidence which does not exist yet is still
  accepted.
- **Boundary ingress without an early refresh.** Settlement computes the
  checkpoint hash once at its end; a queued command admitted before the
  first phase keeps its per-admission refresh. A scheduled packet's ID,
  issue and due times, eligibility cut, queue key, and receipt are claimed
  exactly as before.
- **Publication reservations.** A boundary holds the reservations of the
  plugins with a knowledge-writing boundary system due in it, decided from
  the boundary's cadences and admitted events before the first phase; a
  system of another plugin is not shown, and cannot take, a held
  reservation's unspent share, whatever its dispatch order, while the
  reserving plugin reads its share through the unchanged
  `knowledge_publication_budget()`. A plugin publishing in phases 4 and 13
  has one share for both. Restore validation charges each knowledge change
  by the same rule. Overshooting what a system was shown still fails the
  boundary with `KnowledgeLimitExceeded`. Without reservations the figures
  are the 0.17.0 ones.
- **Consumption batches.** A batch enters only through its provider's
  adapter ingress, with a typed consumption intent per item under the
  item's reserved key. Items settle in order; each is refused alone
  (a rejected `Consume` outcome under its key, the leg still reserved) or
  consumed with its own outcome; several items may draw on one account
  (an item that expects the revision the batch found draws on the account as
  the batch left it); the batch outcome totals the consumed quantity with
  the refused quantity as `remainder`; the lease completes once and leaves
  the root. A batch with no items, more than 256, or a certificate that does
  not bind exactly its targets is one rejected batch outcome with the lease
  left active. Room is measured on the whole result: a batch that does not
  fit is skipped (`archive_backlog`, or `reserved_capacity` when no commit
  or release can make room) and records nothing. A batch that fits alone
  but not beside the batches the boundary already applied is deferred, with
  the `boundary_budget` skip event, to the next boundary at the same
  instant.
- **Resource live buckets.** A boundary attaches, before it settles a
  packet, every live record the packet names and every record those name;
  a pooled demand attaches every account; settling one operation writes
  the same records whatever the number of accounts, and creating an account
  writes its own bucket and its custodian's index. A release build refuses a
  boundary that would write over a live record it did not attach
  (`invalid_boundary`); a debug build also settles every boundary on the
  whole root and requires the same proposal.
- **Resource leases and expiries.** A finished lease (released or expired,
  its report reservation published) leaves the root at once; its receipts
  stay hot terminal records until an archive commit takes them, and the
  outcomes under its keys answer a resend. An acquisition identity still
  starts one lease for the run: a reuse is `idempotency_conflict`, at one
  more archive lookup per lease start. A host `Expire` or
  `ExpireExternalParticipants` is refused at enqueue; a plugin expiry that
  names another boundary than the one settling it is skipped with
  `failed_settlement_checks` and expires nothing early; an expiry that does
  not fit the root is skipped, never deferred.
- **Archive commits.** The resource plugin applies an archive commit by
  grouping the selected keys by bucket and rewriting or deleting each
  bucket once, without decoding the records it does not read; a hot bucket
  holds about two records.
- **Reference package archive.** The acknowledgement of a retention handle
  folds every receipt recorded under it, oldest first, into the root's
  digest chain; a repeated acknowledgement is a no-op; a finalization
  retried after its acknowledgement settled returns `None`. An operation
  whose outcome finds no hot slot, or whose result passes the share of the
  byte cap operations may fill (the cap less a 128 KiB maintenance reserve),
  is skipped with its own `operation_skipped` event (`archive_backlog` or
  `root_limit`), records nothing, keeps its ID free, and settles under the
  same ID once an archive commit made room and the host rebuilt the command
  against the current revision. An economy result past another bounded
  collection is a recorded `query_budget_exceeded` rejection. The economy's
  externality materialization waits for a hot slot and for the operation
  share; `prepare_economy_archive` leaves out an externality outcome the
  force-supply root still holds hot; `CloseMonth` reads its force-supply
  operation hot or archived.
- **Production scope roots.** A host installs one `ProductionState` per
  scope with the scenario, `scope` set, under
  `production_scope_runtime_reference(scope)`; the primary root (`scope`
  absent) is unchanged, so a small world needs nothing new. Every packet
  names its root (`ProductionCommandEnvelope.scope`, the batch envelope, a
  `scope` member on completion steps, witnesses, acknowledgements, and
  wakes, `scope` on archive batches and commits); an output acknowledgement
  is routed by the production source its execution pinned, and the resource
  plugin's participant acknowledgement by the participant's coordinator
  source. A packet naming no installed root is refused with
  `canwu.production.ingress_refused.v1`; a command naming none is a recorded
  command rejection. The lifecycle system loads each root a boundary's
  packets name once, settles them (archive commits first), writes only the
  roots that changed, and writes the boundary activity record naming each
  written root and the first packet that changed its production lifecycle;
  the later systems read that record alone, so a boundary with no production
  work reads one small record, and a boundary that touches many roots may
  settle, publish, and draw for each of them, since every per-root budget
  adds up across roots (only `max_observation_records` and
  `max_observation_records_per_holder` count across the world). Roots share
  no identity: a scope root's completion acquisition IDs and lease and
  output operation keys begin with `{scope}/`, the primary root's hold no
  `/`, and a scope ID holds no `/` (`production_root_names_key`), so no two
  roots can name one resource-side key; a key that breaks the rule is a
  recorded rejection, and every root's validation checks its hot leases and
  executions.
- **Production batch command.** `apply_production_batch_v1` carries many
  operations of one holder against one root. Admission checks the issuer's
  authority once, the root, at most `max_batch_items` items with distinct
  operation IDs, no `ResolveDegradedFacility`, and outcome room for every
  unsettled item; an item whose ID has another operation's outcome refuses
  the command (`IdempotencyConflict`). A batch whose
  `expected_runtime_revision` is set and is not the root's, or whose items
  would take the root past `max_operations_per_boundary`, is refused whole
  with a trace and records nothing, so it can be sent again; a batch without
  an expected revision has each item checked by its own rules against the
  root the items before it left, so a monthly settlement need not predict
  the revisions of packets other plugins land in the same boundary. Each
  item's outcome records the batch envelope as it applied, so a single
  command reusing an item's operation ID meets `IdempotencyConflict`; one
  `canwu.production.batch_settled.v1` event counts the applied, rejected,
  already settled, and refused items.
- **Nothing a production root settles stays for life.** Lease outcomes
  leave with the execution or project that bound the lease; a work order
  that ended without an execution, a lease released or expired without one
  (once every participant grant it recorded has ended), and any other
  outcome archive as residues, candidates after receipts, executions, and
  projects; incident receipts of earlier boundaries fold into the root's
  incident history at its first incident pass; a rolled-out observation head
  is pruned once a newer head of the same holder and site is eligible, on
  every pair the report system visits, and a materialization that would
  roll a head into a full rollover waits as dirty work. Reports are kept for
  life and outlive their heads; restore checks a report whose head left the
  root by its content.
- **Production refusals and duplicates.** A completion step, continuation
  witness, archive commit, or retention acknowledgement that production's
  checks refuse is refused with a trace, whoever queued or scheduled it;
  only a failed store read (`InvalidArchive`) and engine invariants fail the
  boundary. A stale commit under a handle that already has a stale receipt
  counts on that receipt's `duplicate_settlements`. A wake no longer runs
  incident evaluation; a recorded rejection, a continuation witness, and
  archive maintenance drive no incidents, dispatch, or reports; incident
  draws cite the trigger packet, and the incident operation key names the
  root record, so draws of two roots never share an address. Settlement
  checks each operation's outcome room before it applies it, so two
  commands admitted at one free slot no longer fail the boundary. The report
  system reads `knowledge_publication_budget()`, publishes what fits, and
  retries what did not on a wake a minute later; production reserves no
  share itself (register it through `KnowledgeReservedPlugin` to hold one).
- **Paged restores are budgeted.** Before a paged restore allocates any
  value it assembles from pages (every value of the four domain-record
  indexes, every knowledge body and holder ledger, the compact body, the hot
  decision state) it charges the value's canonical length to the host's
  budget; a value that would pass it fails with `RestoreBudgetExceeded`
  before any chunk of it is read, and nothing is restored. A descriptor that
  states more than the budget is refused before any page is read, and one
  whose `assembled_bytes` differs from what its pages assemble is refused as
  `invalid_snapshot`. The budget bounds assembled bytes, not heap: a restore
  holds the assembled values, the state decoded from them, and validation
  copies, and decoded JSON can take many times its text, so hostile pages
  inside a 2 GiB budget can peak at tens of GiB. `DEFAULT` is therefore a
  ceiling for a host's own checkpoints (four times the record ceiling,
  about ten times the world-scale fiscal state), not a bound for untrusted
  pages. The page loader refuses branch counts past the addressable range
  instead of overflowing, and a page graph naming one node page in two
  places is refused.
- **The knowledge ledger is paged.** A paged checkpoint builds the two
  knowledge maps from the live ledger when it is prepared (nothing is kept
  between checkpoints, so a boundary pays nothing); an unchanged body or
  holder keeps its leaf page, and a holder whose entries grow at the end
  keeps its leading chunks. The restore decodes the maps element by element
  through the ledger's own decoder, checks every value sits under its own
  canonical key, rebuilds both maps and requires the envelope's roots (so
  one ledger has one paged form), and then runs the full snapshot
  validation and commitment as before. A world of 4,000 report holders
  (a 9.8 MB ledger), refused in 0.17.0 as "state page bytes exceed the
  bounded page limit", now saves as 16,347 pages and restores in 244 ms;
  a one-day delta is 2,328 pages.
- **The seal hashes each sealed record once.** `seal_evidence` encodes each
  record once, streaming it into both its item commitment and the journal
  root, builds Merkle levels once, materializes a receipt (with its path)
  only for the dependencies the run keeps, no longer rebuilds the index to
  compare it with itself, and moves the index into the segment instead of
  cloning it. Segments, indexes, receipts, and hashes are byte-identical to
  0.17.0's; `verify_archived_segment`, used for every segment a host
  supplies, keeps its full rebuild and comparison. A seal of about 900,000
  index entries falls from 30.8 to 59.2 s to 3.3 to 3.4 s.
- **Runtime state copies.** `fork` is constant-time: it copies no state and
  no journal. The first append on either side while both still hold the
  shared journals copies them (about 53 ms at 65,536 records), so the pair
  costs what the fork alone cost before; a save fork that outlives the
  original's next boundary moves that copy onto the original's boundary,
  and a sealed run's tail keeps the copy small. A plugin registration's
  rollback copy costs nothing. The restore decodes by reference, checks
  unknown fields with a serializer walk that falls back to the full
  comparison whenever it cannot decide, so every refusal and its message
  are unchanged.

Upgrading from 0.17.0, for hosts and plugin authors:

- **Pin `=0.18.0`** for `canwu-api` and every extension.
- **A host that reads `IdempotencyConflict`** as "this request ID is already
  used, take another" accepts `RequestOutcomeRetired` the same way, from
  `process_command`, `enqueue_command`, and `enqueue_decision`. Choose the
  retention from the highest simulation speed and the longest client retry
  or reconnect delay (`RunConfiguration::with_request_outcome_retention`,
  up to 366 days); it is fixed when the run is created and cannot be raised
  later. Allocate request IDs consecutively (a counter the run's state
  restores, or the revision a batch is built against plus an offset), so
  retired IDs collapse into a few ranges; IDs hashed from keys cost about 59
  bytes each for the life of the run. A client that may be away longer than
  the window is answered from the outcomes the host received. After a
  restore, the next free ID is one more than the largest ID in the
  checkpoint's `retired_commands`, `commands`, `queued_commands`,
  `decision_commands`, unadmitted attempts, and pending ingress. After the
  next seal, `archived_evidence_receipt` and `load_archived_evidence_segment`
  no longer find a retired request's attempt, command, events, or ingress
  through the kept receipts.
- **A plugin that reads the provenance of a command ingress record**
  (`plugin_ingress_matches`) declares it as an identity-only dependency, as
  the evidence rule already requires; an undeclared read answers `false`
  while the record is retained and `EvidenceContentUnavailable` once a seal
  removed it. No first-party plugin reads one.
- **A fiscal host** calls `prepare_fiscal_archive(&run, book_limit, &store)`
  and `enqueue_fiscal_archive(&mut run, prepared, &store)` without a
  `sealed_cut`; a type of the host's own that implements `CanwuRun` adds
  `sealed_evidence_cursor`. A sealing host seals at each save. A host that
  decoded report parts itself reads the version-6 form through
  `FiscalReportPart` or `assemble_fiscal_reports`.
- **A resource host** installs opening accounts with
  `ResourceState::into_records`, never `into_record`; replaces
  `ResourceHotTerminalBucketRecord` with `ResourceBucketRecord`; names
  `max_batch_items_per_boundary` instead of `max_mutations_per_boundary`
  (and raises `max_archive_candidates` with it for full batches: a batch of
  256 items needs 1,539 candidates); sets `ResourceConsumption::fulfillment`
  in any consumption it builds; calls `refresh_custodian_index` after
  inserting accounts into a state directly; expires grants with
  `enqueue_resource_completion_expiry_tick`; and no longer reads a finished
  lease through `resource_completion_status`. A plugin that reads accounts,
  grants, definitions, or units from the root names them through
  `ResourceRootReader::attach_live` or `attach_custodian_accounts`, or reads
  the whole root; a reader of a consumption's fulfillment follows
  `ResourceConsumption::fulfillment` through `resource_root_in_view`
  instead of searching every hot fulfillment. A provider that settles many
  small consumptions authorizes one `ConsumeBatch` with a consumption intent
  per item, checks `consumption_batch_can_fit` before it takes the lease,
  and treats a `boundary_budget` skip as a deferral.
- **A routing host** keeps one `RoutingIndex` per network revision, moves it
  across read cuts with `reobserve`, plans with `plan_route_with_conditions`
  when conditions apply, and keys its cache with `RoutingCache::index_key`;
  `plan_route` still works and is faster. A host that stored
  `canwu-routing.v1` plans or snapshot digests treats them as another
  version's. A correspondence host validates a carrier's `routing_connection`
  payloads before publishing them, as before.
- **A society host** that read mobilization candidates, aggregates, or
  projections between phases 8 and 13 of a settling boundary now sees them
  materialized; a host that counted record-change events per settlement sees
  one. A scenario may author `IntergroupRelations::into_record` beside the
  root; a host revises relations with `intergroup_relation_revision_v1`,
  many per packet, and reads them with `load_intergroup_relations`. The
  society outcome retention, if chosen, is fixed before the first boundary; a
  struct literal of `SocietyState` names `relation_vocabulary`.
- **A law host** adds `caseload: None` to `LegalDefinition` literals, or a
  `CaseloadProfileDefinition` to report routine justice in aggregate; a
  host that cites provider packets long after admission raises
  `max_provider_packets` knowing each kept packet costs about 9 µs of every
  law boundary; a host that read the plan from `LegalRuntime`'s JSON reads
  the plan record. An information host that reads
  `delegated_authority_reference` passes only the grant code and decodes
  the ledger payload.
- **A plugin author** who needs a guaranteed share of the publication
  budget registers the plugin through `KnowledgeReservedPlugin::new(&plugin,
  reservation)` or calls `reserve_knowledge_publication` in `register`;
  the reservation is plugin identity, held at every boundary where the
  plugin's publisher is due. A plugin that declared an initial-scenario
  version as payload-required is refused at registration now, not at the
  first seal.
- **A reference-integration host** acknowledges each package archive commit
  it queued before it queues many more (64 unacknowledged commits fit), reads
  a skipped operation with `force_operation_skip` or `economy_operation_skip`
  and rebuilds the command against the current revision before sending it
  again, reads an archived outcome with `force_operation_outcome` or
  `economy_operation_outcome`, passes the run's force-supply root to
  `prepare_economy_archive`, and treats `None` from a finalize helper as
  done.
- **A production host** that needs more than one root installs one
  `ProductionState` per scope with `scope` set (roots are installed with the
  scenario; a run cannot add a scope), sets `limits` (or keeps
  `canonical()`), names the scope in every `ProductionCommandEnvelope`, in
  the batch envelope, and through the `_in_scope` enqueue helpers, prefixes a
  scope root's lease and output keys with `{scope}/` and leaves the primary
  root's keys without `/`, sends a monthly settlement as one
  `apply_production_batch_v1` per holder and root (`max_batch_items` at most
  `max_operations_per_boundary`), and keeps each root's archive lookup pages
  for the heads a restore, replay, or fork passes. Struct literals of
  `ProductionState` and `ProductionLimitsV1` name the new fields; code that
  read `max_mutations_per_boundary`, `max_incident_receipts`, or
  `MAX_HOT_RECEIPTS` reads the per-root bounds; a host that archives reads
  residues through the three new archive key variants. A fixture that drove
  incidents with wakes drives them with applied operations.
- **Every paged restore call passes a budget**, including a downstream
  host's own entry points (a page-store adapter or save-system wrapper that
  calls `from_paged_checkpoint_and_journal`, its `_with_plugins` form, or
  `from_state_pages`). For a checkpoint the host wrote, pass
  `PagedRestoreBudget::new(checkpoint.assembled_bytes)`, the exact charge
  of an honest restore; `PagedRestoreBudget::DEFAULT` (2 GiB) is a ceiling
  for the host's own larger checkpoints. For pages from a source the host
  does not trust, pass a budget near the size it expects (the
  `assembled_bytes` of the checkpoints it writes, with headroom) and
  authenticate the root page ID against one it recorded: the budget bounds
  assembled bytes, not heap. A host that kept its own checkpoint-size
  guard keeps the root check; the budget replaces the guard. Write fresh
  paged checkpoints with 0.18.0 (format 7); a page collector reads the new
  envelope's body chunks and knowledge roots and the manifest's hot-state
  chunks through `StatePageRetentionLedger` as before.
- **A world-scale host may save as a paged checkpoint again**: the knowledge
  ledger no longer needs to fit one page. The continuation checkpoint stays
  the save for a run whose evidence prefix is too long to verify on restore.
- **A host that saves from a fork** on a worker thread keeps doing so;
  `fork` is now constant-time, but if the save fork is still alive at the
  original's next boundary, that boundary pays the journal copy the fork
  used to pay (about 53 ms at 65,536 records on a full-history run; a
  sealed run copies only its tail).
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.18.0; nothing from 0.17.0 loads.

Known limits carried by this release, each stated in its proposal:

- Routes depart as soon as possible at each node; there is no voluntary
  waiting, and an adjustment can make an edge non-FIFO, the `Piecewise`
  class. Conditions act on departures, not on a traversal under way; one
  duration per recurring pattern; a calendar month is not a fixed period;
  `reobserve` trusts the revision the caller names; the default expansion
  budget (10,000 pops, stale pops counted) and the unbounded `RoutingCache`
  are unchanged; `Departures` has no slot cap. Correspondence plans with
  plain `plan_route` (no conditions or index), hashes the holder snapshot
  per plan, and still fails the boundary as `InvalidDomainRecord` on a
  malformed `recurring` payload in a carrier's knowledge
  ([known limits](proposals/recurring-traversal.md#known-limits)).
- The society root is still one record rewritten whole by a settlement that
  changes it (10 MB and about 20 MB of evidence a day at 4,000 cohorts and
  two targets, half of it the materialized views); under the default `Keep`
  the ledger still grows with every rebase and lifecycle delta outcome, and
  transfer outcomes grow under both retentions (about 300 bytes each); the
  relations record is rewritten whole by a revision (about 30 to 40 ms and
  2 MB of evidence at 4,096 edges); society does not follow a region's
  lifecycle; edges are never removed, and observers get no estimate of a
  relation
  ([known limits](proposals/society-intergroup-relations.md#known-limits)).
- A law boundary on a plan of 1,555 jurisdictions still decodes the plan
  once (about 8 ms); the directory's object routes grow with hot legal
  objects; `max_provider_packets` (default now 256, stricter than 0.17.0's
  4,096) bounds how long after admission a provider packet can be cited,
  and the provider index costs about 9 µs per kept packet on every law
  boundary; a delegation claim without `expires_at` stays for the run,
  and a ledger is decoded whole when it changes or is cited; caseload
  history beyond `retained_periods` is the host's to keep
  ([known limits](proposals/law-aggregate-caseload.md#known-limits)).
- Request outcome retention: hashed or random request IDs stay unbounded at
  about 59 bytes per retired request; `RequestIndex::decisions` and
  `decision_commands` keep every decision request for the run;
  `evidence_times` grows with distinct instants (about 2.5 KB a month at
  smoke scale); between seals the pins of the last seal may still hold the
  provenance fact of a retired request's ingress, so an undeclared
  provenance read can answer `false` in a sealed run and fail in a run
  restored later; there is no read-only request status call
  ([non-goals and known limits](proposals/request-outcome-retention.md#non-goals-deferred-work-and-known-limits)).
- `enqueue_command` scans every retained and pinned ingress record for an
  exact re-enqueue (`O(retained ingress)` per call), recorded as a finding
  for a later release
  ([E-29](proposals/request-outcome-retention.md#e-29)); the seal's own
  cost is now about 2.6 µs an index entry (below).
- Paged restore and seal: the knowledge maps are rebuilt from the ledger at
  every paged checkpoint, `O(ledger)` encoding and hashing (about 90 ms for
  the 4,030-body run), though only changed pages are stored, and a restore
  builds them once more to check the roots; the budget bounds assembled
  bytes, not the restore's heap, and the restore still holds a decoded copy
  of the records beside the loaded store while the snapshot path validates
  them; a paged restore still needs, and verifies, the whole evidence prefix
  from the zero cut, so the continuation checkpoint remains the world-scale
  save; the seal still copies the sealed tail and encodes every sealed
  record once, about 2.6 µs an entry
  ([known limits](proposals/paged-restore-budget-and-seal-cost.md#known-limits)).
- The fiscal books are still summed per boundary from every scope of a
  court's partition (50,000 ledger reads at the due instant); the view's
  `current_domain_record_version`, called once per scope row, costs about
  75 ms there; the engine's own share of the due instant and of its heap
  peak (the record writes of 4,000 observers and 2,561 queue pages, the
  journal and commitments) is not reduced; a fiscal host that saves only by
  continuation checkpoint and never seals archives with no refusal in its
  first session and, after the restore, sees such citations refused until
  it seals; external-operation uniqueness is checked within a scope's hot
  books and resolved auditor proposals are capped at 64 per policy, each
  with its reason in the proposal
  ([deviations and limits left](proposals/fiscal-archive-and-due-instant-cost.md#deviations-and-limits-left),
  [the sealed cut](proposals/fiscal-archive-and-due-instant-cost.md#the-sealed-cut-comes-from-the-run)).
- A publisher that does not read the budget, or reads it and overshoots,
  still fails its boundary with `KnowledgeLimitExceeded`; a reservation is
  held at every boundary where its plugin's publisher is due, whether or not
  it publishes; two refreshes of the checkpoint hash remain inside a
  boundary before its first phase (a queued command's admission and a
  command handler's `EnqueuePluginIngress`), where they hash little
  ([engine load and budget guards](proposals/engine-load-and-budget-guards.md)).
- Resource: open demands with their reservations and legs, active transfers,
  leases, report grants, and observation heads stay in the live root, so
  `max_demands`, `max_transfers`, leases, and report grants bound what every
  changing boundary costs (about 790 KB of live root for 500 open household
  demands; an allocation pass over 8,192 due demands leaves a 12.6 MB live
  root); a pooled demand's allocation pass reads every account, about 30 µs
  each (2.0 s at 65,536), so the canonical `max_accounts` stays 8,192 and a
  host that raises it draws on exact accounts or grants; a holder's
  custodian index is one entry rewritten each time the holder gains an
  account (some 250 KB, journaled twice, at 10,000 accounts); one lease per
  holder per simulated minute bounds one holder's batches to one a minute; a
  live bucket holds about four records and is rewritten with each; an
  operation rewrites its outcome's hot bucket with the record already there;
  a batch item costs its boundary about 0.5 ms and 13 KB of journal, so the
  hard bound on batch items per boundary is 2,048; `resource_state`, archive
  preparation, and restore validation read every bucket
  ([known limits](proposals/resource-series-scale.md#known-limits)).
- Reference integrations: the force-supply plugin's acknowledgements of
  resource and externality outcomes, which other plugins schedule, are
  checked against the full byte cap, can fill the maintenance reserve, and
  one that passes the cap still fails its boundary; an externality outcome
  stays in the economy root while its force-supply saga is open or its
  terminal receipt hot; one commit still carries one page of at most 512
  records; superseded lookup pages are reclaimed only from each batch's list
  ([known limits](proposals/reference-archive-receipts.md#known-limits)).
- Production: an item of a batch, like an operation, costs one copy and one
  validation of its root (about 3.5 ms at 1 MB, 170 ms at 13.6 MB), so a
  root of several megabytes settles items slowly and roots are sized by
  scope; a key a host-queued resource operation takes after an execution
  started still strands the execution; roots are installed with the
  scenario and a run cannot add a scope; production reports keep
  `KnowledgeRetention::Keep`, so a holder keeps at most
  `max_observation_records_per_holder` reports for life and later reports
  wait; an activated lease that never starts an execution never ends; a
  re-sent operation whose outcome was archived is applied again, and once a
  cancelled order's residue is archived a re-sent `CreateWorkOrder`
  recreates the order; a forged folded incident receipt or chain is caught
  only by exact replay, and a forged activity record is ignored after the
  domain commit; each observation prune scans the whole rollover table
  twice, negligible at the canonical limits (64 reports × 8,192 heads) and
  heavy at the maxima (about 1,024 keys × 65,536 heads × 6 passes in one
  boundary), until the rollover is indexed by key; a host keeps each root's
  lookup pages for the heads a restore, replay, or fork passes
  ([known limits](proposals/production-series-scale.md#known-limits)).
- Runtime state copies: a fork, or a rollback copy, still costs one copy of
  the retained journals when both sides keep them and one appends, paid at
  the first append (about 53 ms at 65,536 records); a save fork alive at the
  original's next boundary moves that copy onto the original, and a sealed
  run copies only its tail. What is left of a 662 MB restore, about 29 s, is
  mostly validation of the evidence itself (about 14 s), the JSON parse and
  the drop of its tree (about 5 s), the decode (3 s), and the plugins'
  activation checks (the fiscal plugin's about 3.5 s); a sealed run's
  continuation checkpoint remains the save for long campaigns. A commitment
  root of the world, plugin-component, or scheduler domain still collects
  the domain's values into vectors when the domain is dirty
  ([what remains](proposals/runtime-state-copies.md#what-remains)).
- Every limit of the 0.17.0 entry that this release does not touch stands:
  plugin-scheduled resource work waiting on an archive backlog or on
  reserved room is retried, at most about once a day once its delay has
  stopped growing, until the host commits or releases, and the run cannot
  seal while a deferral waits; an activated lease never expires; a
  `Requested` acquisition holds its reservation until it is granted or
  aborted; a production output batch skipped for room, for a taken key, or
  for an output account that changed revision leaves its execution
  `CompletedPendingOutputSettlement`; a continuation runtime
  cannot produce a full snapshot, replay journal, checkpoint journal, or
  paged checkpoint, and its keyed-draw ledger grows for the life of the run;
  what a continuation restore verifies without history is covered only by
  the stored `continuation_hash`; R4 is a plugin obligation; a part of
  institution rows cites the office version and the number of books it
  summed; fiscal report retention clears a closed cycle's figures by
  default, the fiscal knobs are run-bound, an `Interval` report shows the
  state as of its last due boundary, calendar cadences are not expressible,
  and domain-entity report holders stay deferred; several dirty cycles owed
  at once take more than one boundary through the drain packet; the
  continuation gate proves state equality with the run's own registry; the
  Ming-validator item; and the `Send` runtime's `Sync` reliance. Dropped
  from the 0.17.0 and 0.16.0 lists, because this release fixes them: the
  knowledge ledger inside the 4 MiB envelope page of a paged checkpoint, and
  the envelope page bounding the compact body (both paged or chunked now); a
  paged restore allocating what the pages describe with no bound a host can
  set (the restore budget); the world-scale seal's 30 s of double hashing;
  the mid-boundary refresh; the plugin that spends the whole budget before
  information; the engine accepting an unsealable initial declaration; the
  request index's growth with every command ever settled and the monthly
  creep it caused; the due instant's uninvestigated heap peak and the
  fiscal side above its expectation; the whole-state fiscal archive helpers
  and the host-supplied sealed cut; the reference archive's 8,192-receipt
  cap and the economy root that stopped there; the never-retired
  `DelegatedAuthority` records, the quadratic stale-proposal pass, and the
  4,096-packet provider index; the resource items (the archive commit's
  per-record bucket rewrite, the whole-root decode per operation boundary,
  finished leases in the root, the force-supply settlement reading the whole
  root, and the host `Expire` refusal); the society ledger item (bounded by
  the opt-in retention); the production items (a re-sent operation whose
  outcome was archived is still applied again, but a forged plugin-scheduled
  packet is now a refusal with a trace, refused packets drive no incident or
  report, and a commit costs its selected records plus one pass over the hot
  outcomes); and the stable copy of plugin components and core maps for
  phases 1 to 9, `fork` copying every journal, and the per-command
  transaction checkpoint.

Headline measurements, each from its proposal and, where one exists, from
the reports under `benchmarks/baselines/` (release builds, one Windows
x86-64 machine shared with other builds throughout, so elapsed times show
the order of magnitude and byte and allocation counts are exact; the `world`
preset is 200 polities, 50,000 scopes, 4,200 institutions, and 4,000
observers, courts at `Institution` granularity, monthly `Interval` cadence):

| Measure | Workload | 0.17.0 | 0.18.0 |
| --- | --- | ---: | ---: |
| Routing, cold `plan_route` | `routing_scale` grid, 1,296 nodes and 5,040 connections, 72 ferries as 240 slots each | 30.0 ms | 3.5 ms |
| Routing, plan through a compiled index | the same grid | — | about 0.3 ms (compile about 4 ms, once per network revision) |
| Routing, recurring ferries and 568 conditions | the same grid; build the set, plan | — | 0.32 ms, 0.57 ms |
| Routing, rail chain | 512 nodes, 1,021 connections, 10 cold plans | 271.4 ms | 5.8 ms |
| Routing, snapshot JSON with recurring ferries | the same grid | 1.66 MB (slots) | 1.03 MB (recurring) |
| Society `Daily` settlement that moves people | 4,000 cohorts, two targets | 0.85 to 0.91 s, 3 to 4 root writes, 53 MB of evidence | 0.23 to 0.31 s, 1 write, 14 to 20 MB |
| Society queued rebases | 4,000 in one `Monthly` settlement | 32.5 s (66.5 s in month 2) | 0.46 to 0.92 s |
| Society ledger under `LatestSettlement` | 4,000 rebases a month | 1.4 MB a month for good | 1.40 to 1.42 MB every month |
| Intergroup revision | 4,096 edges, 1 to 1,024 changed | — | 29 to 41 ms, about 2.1 MB journaled |
| Law boundary settling one mutation | 1,555 jurisdictions, 1,400 institutions | 100.7 ms | 9.4 ms |
| Law records at activation | the same plan | 3,118 (plan 917 KB rewritten every boundary; directory 612 KB) | 6 (plan written once; directory 0.9 KB) |
| Caseload reports | 1,400 reports a monthly boundary, 12 kept periods | — | 60 to 100 ms, flat to month 14; 730 B a period record, 12.3 MB in all |
| Law boundary per kept provider packet | small plan, 256 / 1,024 / 4,096 packets | 2.8 / 10.0 / 40.0 ms | the same per packet; the default is now 256 |
| Continuation checkpoint at world scale | after months 1, 5, and 24 (institution courts, interval cadence) | 172 MB, about 221 MB, 293 MB | 171.6 MB, 205.45 MB, 206.30 MB (+0.85 MB from month 5 to 24; request index: one month of outcomes and about two retired ranges a month) |
| Compact checkpoint dependencies and kept receipts | smoke preset, months 1 to 12 | +2,520 a month | flat at 8,039 |
| Fiscal due instant, allocation-counting build | 4,000 observers due, 9,603 bodies | 6.52 M allocator calls, 472 MB heap peak, 15.7 MB of payload | 4.26 M, 306 MB, 5.5 MB |
| Fiscal due instant, elapsed in a fresh process | `--rows interval`, three alternating rounds | 1,827 to 4,054 ms (quiet: 1,259 ms) | 1,259 to 1,858 ms |
| Fiscal archive commit, host side | 256 and 4,096 books | 6.15 M and 6.90 M allocator calls; 1,402 and 1,813 ms | 98 K and 1.19 M; 166 and 501 ms |
| Held knowledge after 24 months | world preset | 14,138 bodies, 15.13 MB | 14,138 bodies, 5.67 MB |
| Mid-boundary ingress over many components | 20,000 components, 64 `SetComponent` + `ScheduleIngress` pairs | 1.8 to 2.1 s | 0.10 to 0.11 s |
| Resource operation boundary | 16,384 accounts, no backlog | 100 ms, 9.49 MB of journal | 1.27 ms, 8.3 KB |
| Resource operation boundary | 65,536 accounts, 16,000 hot records | — | 0.72 ms, 10.9 KB |
| Resource archive commit | 16,054 records beside 16,384 accounts | 713 ms, 30.3 MB | 370 ms, 17.1 MB |
| Consumption batch | 32 and 256 items, adapter ingress | — | 14 to 28 ms, 432 KB; 105 to 151 ms, 3.26 MB |
| Household consumptions, live root after | 500 households, one lease each / batches of 256 | 1.85 MB, 500 finished leases left | 262 KB, none left / 2.9 KB |
| Economy commit chain | settled commits, root size, operation boundary | refused at 8,192; 3.52 MB; 231 ms | 25,600 and flat; 37.3 KB; 3.7 ms |
| Reference roots after ten simulated years | monthly maintenance | force-supply 89.8 KB, economy 92.8 KB | 53.8 KB, 43.1 KB, flat from year 1 |
| Production, 64 single commands | `production-archive-profile --preset scale`, 0.99 MB root | 2.39 s apply (956 ms admission) | 188 ms (526 ms) |
| Production, one `CreateWorkOrder` | the same root: admission / apply | 211 ms / 288 ms | 12 ms / 57 ms |
| Production, scope batch of 64 items | a 400-scope world of 25,600 sites (13.4 MB of roots): admission / apply / journal | — (a root held at most 2,048 sites) | 1.6 ms / 24 ms / 140 KB; idle boundary 0.14 ms |
| Production, scope batch of 64 items | 400 scopes of 160 sites (64,000 sites, 31.9 MB) | — | 2.4 ms / 52 ms / 233 KB |
| Production archive commit, prepare | 1,023 executions beside 8,000 unrelated outcomes | 279 to 384 ms | 108 ms |
| `fork` | a run of 65,536 records / the unsealed world after a burst | 53.3 ms / 0.77 to 0.93 s | 0.025 ms / 0.1 to 0.2 ms (786,706 → 156 allocations; the first appending boundary after the fork pays 53.5 ms) |
| World-scale admission boundary, every scope | 4,200 commands | 1.7 to 2.4 s | 0.9 to 1.0 s |
| Restore of the 662 MB world snapshot | three runs, byte-identical snapshot | 47.7 to 71.4 s | 28.7 to 44.8 s |
| Continuation restore | month 14 of the continuation profile | 31 to 48 ms | 19 to 23 ms |
| Seal, about 900,000 index entries | `continuation-profile --seal-months 3 --commands 280 --churn 15000`, whole `seal_evidence` | 30.8 to 59.2 s (index 7 to 15 s, verify 20 to 47 s, receipts 3 to 11 s) | 3.3 to 3.4 s (index 2.3 s, verify 0.24 s, receipts 0.02 s), byte-identical segments |
| Paged checkpoint with 4,000 report holders | `continuation-profile --report-holders 4000 --report-bytes 2000 --paged`, a 9.8 MB ledger | refused (the envelope page) | 16,347 pages, 12.3 MB, prepared in 89 ms; restored with its prefix at `assembled_bytes` (10.2 MB) in 244 ms; one-day delta 2,328 pages, 1.0 MB, 44 ms |

The hash algorithms are unchanged. The engine version in every checkpoint
hash changes, first-party plugins that take their plugin version from the
crate version report a new one, and the exact engine-version check rejects
0.17.0 saves; retain the 0.17.0 engine to read them.

Version 0.17.0 is a pre-1.0 minor release. Its changes come from one design,
[fiscal observers at scale](proposals/fiscal-observers-at-scale.md), Phase 3
of [world-scale fiscal state](proposals/world-scale-fiscal.md) and the rest
of downstream gap G-15/G-16, which changes the generic knowledge ledger,
every plugin that publishes knowledge, and the fiscal extension; and from the
continuation gate (E-27), which this release commits as a release test. What
changed, in one list:

- A boundary has one **publication budget** of record bodies, holder entries,
  and payload bytes, shared by every publishing system in dispatch order and
  read with `SimulationView::knowledge_publication_budget()`. The per-system
  count of 64 publication batches is gone.
- A `PublishKnowledge` directive carries **groups** of holders and drafts.
  Each record body is stored **once**, and each holder holds a **holder
  entry** with its own stored local ID and its own supersession, so one body
  can serve many holders, and a body is encoded, hashed, and kept once per
  boundary for the overlay, the ledger, and the journal.
- A knowledge schema declares a **retention** policy. Under
  `RetireWhenSuperseded` an entry a new entry of the same holder supersedes
  is cleared at publication, in the same commit, live and in replay alike;
  `Keep`, the default, is the 0.16.0 behaviour.
- One `KnowledgePublished` event per directive, naming every holder.
- Evidence that cites an initial-scenario record version resolves through an
  index built once per scenario (E0), not a scan of every initial record.
- The knowledge commitment is chunked (commitment format 6) and a snapshot
  stores bodies and holder entries (snapshot format 9).
- Fiscal reports gain a **report cadence** (`OnChange` or `Interval`), an
  **institution granularity**, a report schedule record, a bounded parked
  rotation, and cheaper part encoding, digests, and queue reads; the report
  share of the engine's budget and the retention of report records are host
  knobs, fixed for a run.

**Same version only.** Canwu crates depend only on the exact same version of
each other: every first-party crate requires `=0.17.0` of every other
first-party crate it uses, and a host pins `canwu-api = "=0.17.0"` and the
same version of every extension. Nothing written by 0.16.0 is read by
0.17.0. There is no migration and no decoding of an old shape: the exact
engine-version check refuses every 0.16.0 snapshot, checkpoint journal, paged
checkpoint, continuation checkpoint, replay journal, evidence segment, and
scenario that records its engine version, and most would also be refused by
their format or schema versions (snapshot format 9, commitment format 6,
checkpoint/journal format 6, paged envelope format 6, continuation format 2,
fiscal runtime schema 6, `fiscal_report` schema 5). A scenario built with
0.16.0 types is rebuilt with the 0.17.0 types; its `knowledge` ledgers are
encoded as bodies and holder entries. Retain the 0.16.0 engine to read
0.16.0 data.

Formats and schemas that change, each deliberately versioned:

| Item | 0.16.0 | 0.17.0 | What changed |
| --- | --- | --- | --- |
| Snapshot format | 8 | 9 | `KnowledgeSnapshot::records` (and a scenario's `knowledge`) encodes `{ bodies: [...], holders: [{ holder, next_local, entries: [{ record, local, supersedes, contradicts }] }] }`, bodies in ID order, holders in holder order, entries in local order; decoding refuses a body no holder holds, an entry naming a missing body, a local ID that is zero, out of order, or at or above `next_local`, an empty holder whose `next_local` is 1, a relation that does not resolve within its holder, and a duplicate or unordered body or holder; a holder emptied by retention stays encoded with its `next_local` |
| `COMMITMENT_FORMAT_VERSION` | 5 | 6 | the knowledge root is `canwu.commitment.knowledge.v3` over the actor sub-root and a chunked ledger root: a 32-byte leaf hash per holder entry, cached and recomputed only where an entry changed, chunk roots over `KNOWLEDGE_COMMITMENT_CHUNK_ENTRIES` (256) local IDs, a holder root over its chunks, and the ledger root over the holder roots; the append-only records accumulator in global ID order is gone, so an entry can leave; the boundary record hash covers the new shape of `knowledge_changes` (bodies by digest, per-holder entries, the supersession mode); every checkpoint hash, `v1:` boundary state commitment, boundary hash, and `boundary_chain` root therefore differs from 0.16.0 |
| Checkpoint/evidence-journal format | 5 | 6 | `BoundaryKnowledgeChange` carries `supersession`, the bodies it stored (`records: Vec<Arc<KnowledgeRecordBody>>`, shared with the ledger) and each holder's entries (`holders: Vec<HolderPublication>`); one `KnowledgePublished { holders, record_count, entry_count }` event per directive; segments keep their shape, item encoding, and IDs, and their `format_version` field reads 6 |
| `PAGED_CHECKPOINT_FORMAT_VERSION` | 5 | 6 | the envelope embeds the format-6 checkpoint and the format-9 snapshot; the knowledge ledger still lives inside the 4 MiB envelope page (paging it, E4, is later work) |
| `CONTINUATION_CHECKPOINT_FORMAT_VERSION` | 1 | 2 | embeds snapshot format 9; the hash domain stays `canwu.continuation-checkpoint.v1` |
| `PluginDescriptor` | — | — | every registered `PluginKnowledgeSchema` carries its `retention`, so the persisted descriptor of a plugin that publishes knowledge records the policy and a run restores and replays only with a plugin that declares the same one |
| `fiscal_report` knowledge schema | 4 | 5 | the summary carries the binding's `granularity` and `cadence`; a part of institution rows carries `books_summed`; versions 1 to 4 are no longer registered, so a scenario whose knowledge carries one is refused |
| `FISCAL_RUNTIME_SCHEMA_VERSION` | 5 | 6 | `FiscalObserverBinding::granularity` and `cadence`; `FiscalReportQueueEntry::due_at` is the one due field, with the `Interval` meaning; the new record kind `report-schedule` (`FiscalReportSchedule { page_due, parked_pages }`, identity `primary`); `FiscalRoot::earliest_due`, `parked`, and `parked_cursor` replace `queue_pages`; `FiscalOffice::mechanisms` and `observers` (a map of `FiscalOfficeObserver { first_row, granularity, interval }`) |
| `canwu-fiscal` plugin | `0.3.0-experimental` | `0.4.0-experimental` | a new semantic hash; the three knobs are in the descriptor: `with_report_cadence` as the wake cadence of `wake-fiscal-reports-on-cadence-v1`, `with_report_budget` in the report system's name (`materialize-fiscal-reports-v1/share/{bodies}/{entries}/{bytes}` for a custom share; the default keeps the plain name), and `with_report_retention` in the registered report schema |

The `canwu-fiscal` semantic identity differs from 0.16.0 (version and hash).
The other first-party plugins that register a knowledge schema (military,
movement, information, correspondence, resource, production, technology)
declare `KnowledgeRetention::Keep` and keep their semantic hash constants;
their persisted descriptors gain the field, which no cross-version
comparison ever sees, since no 0.16.0 save loads. As with any version
change, the engine version in every checkpoint
hash changes and first-party plugins that take their plugin version from the
crate version report a new one.

New and changed public contracts, by crate:

- `canwu-knowledge`, re-exported by `canwu-sim` and `canwu-api`:
  - A record is stored as a `KnowledgeRecordBody` (`id`, `schema`,
    `subjects`, `payload`, `as_of`, `learned_at`, `confidence_per_mille`,
    `origin`) held once, and a `HolderEntry { record, local, supersedes,
    contradicts }` per holder. `KnowledgeRecord` keeps its fields and is the
    assembled form a reader gets (`KnowledgeRecord::assemble(holder, entry,
    body)` and `into_parts` convert); `HolderLedger::get`, `iter`, and
    `values` return it by value, and `HolderLedger::entry`, `body`, and
    `entries` read the stored forms. A holder's local IDs are stored, come
    from the holder's own counter, never move when an entry leaves, and are
    read with `HolderLedger::local_of` and `id_of`.
  - `HolderLedgers` gains `insert_body`, `insert_publication` (bodies and
    entries, atomically, with every relation resolved), `remove_entry`,
    `remove_body`, `retire_superseded_by`, `body`, `body_digest`,
    `body_holder_count`, `body_count`, `bodies` (`BodiesById`),
    `last_body_id`, `commitment_root`, and `refresh_commitment`;
    `insert(KnowledgeRecord)` stays as the authoring path. Removed: `record`,
    `records`, `records_after`, `record_count`, `last_record_id`, `remove`,
    indexing by record ID, and `RecordsById`. `KnowledgeBodyDigest`,
    `KnowledgeEncodingError`, `KnowledgeLedgerError`, `HolderEntriesIter`,
    and `KNOWLEDGE_COMMITMENT_CHUNK_ENTRIES` (256) are new and re-exported
    by `canwu-api`; the runtime's overlay type `StagedKnowledgeEntries` is
    public in `canwu-knowledge` only. Each holder's current-record index is
    keyed by SipHash keys that store the exact kind or subject beside the
    key and fall back to exact comparison after any collision, so a lookup
    never depends on key values and neither the commitment nor a restore
    uses them. Iteration stays forward only. Source-incompatible.
  - `KnowledgeRetention::{Keep, RetireWhenSuperseded}` (default `Keep`).
  - `KnowledgeRecordDraft::payload_bytes()` and
    `KnowledgeRecordBody::payload_bytes()` return `Result<usize,
    KnowledgeEncodingError>`: the compact JSON length of the payload, which
    is exactly what the budget charges. Additive.
  - `KnowledgeQueryResult` gains `retention: BTreeMap<KnowledgeSchemaId,
    KnowledgeRetention>` (serde-default): the policy of every schema the
    query named, or of the returned records' schemas when it named none, so
    a research host can tell when `FullHistory` shows what `CurrentHeads`
    shows. `with_retention` fills it. Additive, except for struct literals.
  - The encoded ledger is the format-9 shape above. Source-incompatible for
    JSON a host wrote by hand.
- `canwu-sim`, re-exported by `canwu-api`:
  - `BoundaryDirective::PublishKnowledge { visibility, producer_correlation,
    supersession, groups, summary }` replaces `{ holder, visibility,
    producer_correlation, records, summary }`. A
    `KnowledgePublicationGroup { holders, records }` publishes every draft
    to every holder of the group (`holders` sorted and unique).
    `KnowledgeSupersession::Explicit` applies each draft's `supersedes` and
    `contradicts` to the one holder of its group, so a group of one holder
    with `Explicit` is the 0.16.0 directive; `CurrentOnSubjects` lets the
    engine compute, per holder, the holder's current records of the draft's
    kind that carry every subject of the draft (the `knowledge_heads` rule)
    and name them in that holder's entry, and requires empty relation lists
    on the drafts. A group with a duplicate holder, an `Explicit` group of
    more than one holder, a `CurrentOnSubjects` draft with relations, or one
    whose match is truncated fails the boundary with
    `InvalidKnowledgeRecord`. Source-incompatible.
  - `KnowledgeLimitsV1` loses `batches_per_system_boundary` and gains
    `holder_entries_per_batch` (4,096), `holder_entries_per_boundary`
    (32,768), and `payload_bytes_per_boundary` (64 MiB);
    `records_per_boundary` rises from 10,000 to 32,768;
    `records_per_batch` (1,000) now bounds the bodies of one directive over
    all its groups. Source-incompatible for struct literals and for code
    that read the removed field.
  - `SimulationView::knowledge_publication_budget()` returns a
    `KnowledgePublicationBudget { records, holder_entries, payload_bytes,
    records_per_batch, holder_entries_per_batch }`: what the boundary may
    still publish at this system's cut, after every proposal of earlier
    phases and of earlier systems of this phase, with the per-directive
    bounds a publisher splits its groups against. `admits(records,
    holder_entries, payload_bytes)` and `take(...)` (which also says whether
    it took; both `#[must_use]`) keep a publisher inside it. It needs no
    read declaration. Additive.
  - `PluginKnowledgeSchema::retention: KnowledgeRetention` is a new field
    (struct literals must name it). `Simulation::knowledge_retention(&schema)`
    and `CompactedSimulation::knowledge_retention` read a registered
    schema's policy. Every version of a knowledge kind must declare the
    same retention, because a kind's entries supersede across its versions:
    plugin registration refuses a plugin whose versions differ, and a
    snapshot whose descriptors do is refused at load.
  - `BoundaryKnowledgeChange { plugin, system, phase, producer_correlation,
    visibility, summary, supersession, records, holders }` with
    `HolderPublication { holder, entries }`, `entry_count()`, `body(id)`,
    and `records_of(&holder)`, which assembles the records one holder
    received. The bodies are the ledger's own `Arc`s. Source-incompatible.
  - `BoundaryReceipt` gains `knowledge_entry_count`; `knowledge_record_count`
    counts bodies and `knowledge_batch_count` directives.
    `SimulationView::knowledge_record_count_in_namespace` counts bodies.
  - `KnowledgePublished { holders: Vec<KnowledgeHolderRef>, record_count,
    entry_count }` replaces `{ holder, record_count }`; its audience is
    `EventAudience::KnowledgeHolders(holders)`, a new variant in
    `canwu-event` (`KnowledgeHolder(_)` stays for other uses), so each
    holder's `visible_changes_since` sees the event. Source-incompatible
    for exhaustive matches and for code that read `holder`.
  - A proposal that publishes past the remaining budget fails the boundary
    with `KnowledgeLimitExceeded`, as a directive past its per-directive
    bounds does. `KnowledgeEncodingError` converts into `CanwuError`
    (`InvalidKnowledgeRecord`); a staging misalignment inside the kernel is
    `InvalidBoundary`. A restored run keeps the ledger it rebuilt from the
    journal, its bodies shared with the journal and held once.
  - `SNAPSHOT_FORMAT_VERSION` 9, `COMMITMENT_FORMAT_VERSION` 6,
    `CHECKPOINT_JOURNAL_FORMAT_VERSION` 6, `PAGED_CHECKPOINT_FORMAT_VERSION`
    6, `CONTINUATION_CHECKPOINT_FORMAT_VERSION` 2.
  - `knowledge_heads`, `knowledge_records`,
    `knowledge_holder_accepts_publication`,
    `knowledge_changes_by_correlation*`, `KnowledgeQuery`, `KnowledgeCursor`,
    `KnowledgeRecordView`, `KnowledgeWriteGrant`, and
    `MAX_KNOWLEDGE_PAGE_SIZE` keep their signatures and meaning. E0 adds no
    public type.
- `canwu-api`:
  - `CanwuViewer::query_knowledge`, `query_holder_knowledge`,
    `CanwuRun::admin_query_knowledge`, and `audit_knowledge_record` keep
    their signatures; the query results carry `retention`, and the audit
    read resolves a stored holder-local ID, so a record keeps its local ID
    after another entry of the holder is cleared.
  - The Cargo feature `continuation-gate` (off by default) is a release
    test, never enabled by CI or by an application: with it on, every
    `Canwu` keeps a sealed shadow run restored from its own continuation
    checkpoints, runs every mutation on both, and panics with `continuation
    gate:` on any divergence of results, checkpoint hash, or state hash, or
    when an exact replay differs. Its hooks are `#[doc(hidden)]`. A new
    `&mut self` method on `Canwu` goes through `gated!` or drops the gate's
    shadow (`AGENTS.md`). [Releasing](releasing.md) and the
    `canwu-contributor-release` skill run it before a release is tagged.
- `canwu-fiscal`:
  - `FiscalObserverBinding` gains `granularity: FiscalReportGranularity`
    (`Scope`, the default, or `Institution`) and `cadence:
    FiscalReportCadence` (`OnChange`, the default, or `Interval { every,
    offset }`, aligned to `SimTime::EPOCH`, both whole minutes with `offset
    < every`), both serde-defaulted so a 0.16.0 scenario that names neither
    behaves as before; neither changes with `RebindObserver`.
    `FiscalReportCadence::staggered(every, index, stride)` spreads offsets,
    `is_interval` reads the kind, and
    `FiscalObserverBinding::scheduled_cadence` gives the cadence a binding
    is served by (`OnChange` once removed). `FiscalState::add_observer`
    queues the binding's first report at its first due time, the first
    aligned time at or after the state's `historical_context.updated_at`.
  - `FiscalReportQueueEntry { due_at, cycles, whole, republish, parked }`
    keeps its fields; `due_at` is the one due time and, for an `Interval`
    binding, the next aligned time. `FiscalReportSchedule { page_due,
    parked_pages }` is the payload of the new record
    `canwu.fiscal:report-schedule` (`FiscalReportScheduleRecord`,
    `FiscalRecordKind::ReportSchedule`, `fiscal_report_schedule_reference`).
    `FiscalRoot` gains `earliest_due`, `parked`, and `parked_cursor` and
    loses `queue_pages`. `FiscalOffice` gains `mechanisms` and lists its
    `observers` as `FiscalOfficeObserver { first_row, granularity, interval
    }` with `row(rank, mechanism, mechanisms)`; `FiscalObserverRows::span`
    takes the granularity; `FiscalState` gains the public field
    `report_schedule`, which `into_records` derives. Source-incompatible,
    struct literals of `FiscalState`, `FiscalReportSummary`,
    `FiscalReportPart`, and `FiscalObserverRows` included.
  - `FiscalReportSummary` gains `granularity` and `cadence`;
    `FiscalReportPart` gains `books_summed: Option<u32>`; an institution row
    of `FiscalReportRow` carries the institution and mechanism and an empty
    `scope_binding_id`. `MAX_FISCAL_OBSERVER_ROWS` (16,384) also caps
    institution rows; sums saturate at `u64::MAX`.
  - `FISCAL_PARKED_CHECKS_PER_BOUNDARY` (16) is new.
  - `FiscalPlugin::with_report_cadence(SystemCadence)` (the wake cadence,
    distinct from a binding's report cadence) and
    `report_cadence()` add the phase-13 system
    `wake-fiscal-reports-on-cadence-v1`, which writes nothing;
    `EventDriven` is refused at registration (`InvalidPluginRegistration`).
  - `FiscalReportBudget { bodies, entries, payload_bytes }` is fiscal's
    share of a boundary's publication budget: `FiscalReportBudget::DEFAULT`
    is half of `KnowledgeLimitsV1::CURRENT` (16,384 bodies, 16,384 entries,
    32 MiB) and `MINIMUM` two bodies, two entries, and 128 KiB (a summary
    and one part of the largest payload); `FiscalPlugin::with_report_budget`
    sets it and `report_budget()` reads it, and registration refuses a
    share outside that range (`InvalidPluginRegistration`). A custom share
    is carried in the report system's name
    (`materialize-fiscal-reports-v1/share/{bodies}/{entries}/{bytes}`; the
    default keeps the plain name), so it is in the plugin descriptor. The
    report system publishes the least of its share and what the engine has
    left at its cut; each holder's records are one `Explicit` group, the
    groups are packed into directives up to the per-directive bounds (ten
    directives at the world due instant), and parts are cut so that 64 KiB
    always remains for the summary. `FiscalPlugin::with_report_retention`
    (default `RetireWhenSuperseded`; `report_retention()` reads it) sets
    the `fiscal_report` schema's `retention`.
    `MAX_FISCAL_REPORT_RECORDS_PER_BOUNDARY` is deleted.
  - `compute_projection`, `fiscal_reports`, `fiscal_reports_of_holder`,
    `assemble_fiscal_reports`, the pending bitmap, `is_stale`, and the line
    scheme (`1 + slot × 1,024 + part`) are unchanged.
- `canwu-military`, `canwu-movement`, `canwu-information`,
  `canwu-correspondence`, `canwu-resource`, `canwu-production`,
  `canwu-technology`: no public type changes; each builds the new directive
  (one `Explicit` group of one holder). Military, movement, information, and
  technology read the budget: military publishes commanders in ID order
  while the next commander's whole report fits; movement keeps
  `MovementLimitsV1::report_holders_per_boundary` (64) and also stops at the
  budget; information keeps its chunking and a chunk also stops at the
  budget: a chunk whose first record does not fit is deferred whole, the
  operation returns to awaiting publication, and the next boundary at the
  same instant retries, so information never fails a boundary for the
  budget; technology keeps `max_publications_per_boundary` (32) and records
  a publication past the budget as a rejection with its existing event,
  whose summary says when the engine's shared budget was the limit.

The source-incompatible changes are the directive, the knowledge ledger
types and their removed reads, `KnowledgeLimitsV1`,
`PluginKnowledgeSchema::retention`, `BoundaryKnowledgeChange`,
`KnowledgePublished`, the `EventAudience` variant, the fiscal binding,
root, office, queue, state, summary, part, and observer-rows fields, and the
removed fiscal cap. The release is therefore a minor version.

Version 0.17.0 also changes these behaviours, which are visible to existing
code and runs:

- **One budget, read before publishing.** The budget is spent in dispatch
  order: phase 4 before phase 13, and within a phase in the registry's
  `(phase, plugin, system)` order. A system sees exactly what earlier
  phases and earlier systems of its own phase have taken, so a publisher
  that reads the budget and defers what does not fit never fails a
  boundary. Overshooting it is the undeclared-write class, not an expected
  refusal: the boundary fails with `KnowledgeLimitExceeded`, because a
  publication the engine cut would leave the plugin's own state writes
  believing the records were published. Fairness between plugins is the
  host's composition problem.
- **One copy per body.** A body is validated once, encoded once (streamed
  into its digest), and wrapped in one `Arc` shared by the same-boundary
  overlay, the ledger, and the journal; the proposal's duplicate check keeps
  digests, not bytes. The same `(holder, body)` twice in one proposal is
  still refused.
- **Per-holder supersession.** A holder's current records are the entries
  no entry of the same holder names in `supersedes`; `knowledge_heads` keeps
  returning global IDs. A holder sees local IDs, its own entry's relations,
  and the body; it cannot tell a shared body from a private one, and its
  local IDs come from its own counter, so the 0.16.0 residual (global IDs
  showing allocation gaps) ends.
- **Retention at publication.** Under `RetireWhenSuperseded`, when a new
  entry of holder *H* supersedes *H*'s entry *S*, *S* leaves *H* in the
  commit of the publishing boundary: it leaves the entries, the local-ID
  map, and the current-record index; every entry of *H* that named *S* in
  `supersedes` or `contradicts` drops that ID, so "every relation of an
  entry resolves within its holder" holds at all times; and when no holder
  holds *S*'s body, the body leaves the ledger and its namespace count.
  Retention follows the superseding entry's schema, runs in holder order
  then ID order, never fails a boundary, and is not tied to a seal, so a
  sealed run and its unsealed twin keep the same state hash and checkpoint
  hash in lockstep (the plan's "after a seal" was changed for that reason,
  recorded in the proposal). `FullHistory` of a retiring schema shows only
  current entries, and the query result says so;
  `knowledge_changes_by_correlation*` still return what the boundary
  published, retired or not, from retained evidence; `visible_changes_since`
  is events, unchanged; saves hold only current entries. An entry of a dead
  person is never cleared (nothing can supersede it) and stays while the
  holder does.
- **Restore validation rebuilds the ledger.** A restore builds the ledger
  boundary by boundary from the journal, recomputes every `CurrentOnSubjects`
  list, applies retention, checks each directive's bounds and the
  per-boundary budget, and compares the result with the saved ledger, so a
  tampered relation list, a retained entry the policy says was cleared, a
  `next_local` below an entry's local ID, or a chunk or holder root that
  does not match is refused at load.
- **One event per directive.** `KnowledgePublished` names the directive's
  holders (sorted, at most `holder_entries_per_batch`) and its total body
  and entry counts; a host that wants one holder's own count reads its
  ledger (`fiscal_reports` for fiscal). 0.16.0's one event per holder would
  have been 4,000 events at the fiscal gate, each admitted as ingress by the
  next boundary.
- **Initial-version evidence is indexed.** A publication citing a record at
  its initial-scenario version resolves through an index of `(reference,
  version)` built once per scenario and shared by the runtime, its forks,
  and snapshot validation; the scan of every initial record (about 320 µs
  per citation at 68,000 records) is gone. No format changes.
- **Fiscal report cadence.** An `Interval` report is published by the first
  boundary at or after each due time that runs the report system, with what
  changed since its last publication and its summary, and never between due
  times, so between due times it shows the records as of its `as_of`
  boundary. An active `Interval` binding always has exactly one queue entry,
  due at one of its due times: created when the binding is added, merged
  into by settlement without moving `due_at` (settlement reads the office's
  observer list, not the observer records), and queued again at the next due
  time by the report system whether or not it published. At a due time at
  which nothing changed, the summary alone is republished once the report
  has been published at least once, so `as_of` advances and silence never
  means "no report". A rebound `Interval` binding keeps its due time (the
  new holder gets the whole report then; the old keeps its report until
  then); a removed binding's report is withdrawn at once. `OnChange` is the
  0.16.0 behaviour. The report schedule keeps each queue page's earliest
  due time and the pages with parked entries; the root keeps the earliest
  of all, so a boundary before it, with nothing parked, reads the root
  alone, and one at or after it decodes only the pages whose earliest due
  time has come. `audit_fiscal_records` checks the chain from the pages to
  the root and that every active `Interval` binding has its one entry at
  one of its due times; an entry of a removed binding that names no work is
  refused. No future-dated packet is scheduled.
- **Waking the report system.** The report system stays event-driven. A
  host whose boundaries can pass without any event registers
  `with_report_cadence(cadence)`: every boundary of that category with no
  event reads the root and, when `earliest_due` has come and the run can
  schedule ingress, schedules the drain packet due at once, so the next
  boundary at the same instant runs the report system (the engine refuses
  two phase-13 writers of the same records, so the report system itself
  cannot also be registered on the cadence). Parked entries alone wake
  nothing.
- **Institution rows.** An `Institution` observer has one row per visible
  institution and mechanism (the office lists its scopes' mechanisms), its
  facts the sums of the institution's hot books of the cycle of that
  mechanism per unit and payment form, rendered at the observer's
  confidence; `compute_projection` sums the same way. A part of institution
  rows cites the current version of each office its rows belong to and
  counts the books it summed (`books_summed`, excluded from the digest), so
  a change of the count alone does not republish it; that is weaker
  provenance than a scope part's ledger citations.
- **Parked rotation.** Each run of the report system checks the holders of
  the next `FISCAL_PARKED_CHECKS_PER_BOUNDARY` (16) parked entries after the
  root's cursor (the cursor's page after the cursor, later pages, earlier
  pages, then the cursor's page up to the cursor), and publishes what a
  revived holder is owed, so a revived holder is published to within
  `ceil(parked / 16)` runs rather than by the reviving boundary; the cursor
  is cleared when a run checked every parked entry or nothing is parked.
- **Fiscal cost cuts.** Part and summary payloads are built directly (no
  `to_value` round trip); part digests are over a compact binary encoding of
  the rows (`canwu.fiscal.report-part.v2`); each index page is decoded once per page per
  boundary; settlement reads each office's observer list once.
- **Expected refusals, unchanged.** No fiscal packet fails a boundary; owed
  work past the budget waits for the drain; an observer with an unreachable
  holder is parked; a report with no hot cycle is not published.
- **Drains only after progress.** The report system schedules the drain
  packet only when its boundary did some of the owed work (published a part
  or a withdrawal, or finished a queue entry). When earlier publishers left
  no room, the owed work waits for the next boundary that runs the report
  system (one with an event, or the wake cadence) instead of filling the
  instant with drain boundaries that publish nothing.

Upgrading from 0.16.0, for hosts and plugin authors:

- **A plugin that published knowledge** wraps its 0.16.0 directive: where it
  wrote `PublishKnowledge { holder, visibility, producer_correlation,
  records, summary }`, it writes `supersession:
  KnowledgeSupersession::Explicit` and `groups: vec![KnowledgePublicationGroup
  { holders: vec![holder], records }]`. Nothing else about grants,
  `visibility` (which applies to every group), schemas, or drafts changes.
  A plugin that publishes the same bodies to several holders puts them in
  one group, and uses `CurrentOnSubjects` when each holder should supersede
  its own current record on the same line.
- **A plugin that paced itself** by `batches_per_system_boundary` reads
  `view.knowledge_publication_budget()` at the start of its system, sums
  each directive's bodies, holder entries (holders × drafts per group), and
  `draft.payload_bytes()?`, calls `budget.take(bodies, entries, bytes)`
  before building each directive, and defers or records as a rejection what
  does not fit, as the first-party publishers do. Never publish what the
  read did not admit.
- **Every registered knowledge schema names `retention`.** `Keep` keeps the
  0.16.0 behaviour. Choose `RetireWhenSuperseded` for a schema whose
  records are lines a newer record replaces, such as reports; the holder
  then keeps one entry per line. The policy is plugin identity: changing it
  needs a new run.
- **A host that read the journal or events** matches
  `KnowledgePublished { holders, record_count, entry_count }` and
  `EventAudience::KnowledgeHolders`, and reads a boundary's publications
  through `BoundaryKnowledgeChange::records_of(&holder)` or its `records`
  and `holders` fields. Struct literals of `KnowledgeLimitsV1`,
  `PluginKnowledgeSchema`, `KnowledgeQueryResult`, and
  `BoundaryKnowledgeChange` name the new fields.
- **A host that queries knowledge** sees `KnowledgeQueryResult::retention`;
  under `RetireWhenSuperseded`, `FullHistory` is `CurrentHeads`. A host that
  needs a superseded record's history keeps `Keep` on that schema or its own
  archive of the records it received.
- **A fiscal scenario** that sets no `granularity` or `cadence` is
  unchanged. For many observers, give each `Interval` with
  `FiscalReportCadence::staggered(every, index, stride)` and courts
  `Institution`, set `historical_context.updated_at` to the run's start
  before `add_observer`, and register `with_report_cadence` (the wake
  cadence: the `SystemCadence` on which `wake-fiscal-reports-on-cadence-v1`
  runs, distinct from a binding's report cadence) when the host's
  boundaries can pass without events. The knobs `with_report_cadence`,
  `with_report_budget`, and `with_report_retention` are recorded in the
  plugin descriptor (the share in the report system's name, the retention
  in the registered schema): they are chosen before a run's first boundary,
  and a restore, an exact replay, or a fork with a plugin of another setting
  is refused as a plugin-identity mismatch.
- **A fiscal host that read closed cycles' figures from old report records**
  sets `with_report_retention(KnowledgeRetention::Keep)`: under the default,
  a closed cycle's parts leave the holder's ledger once the empty parts
  supersede them, and a superseded record stays only in the boundary
  evidence that published it, until a seal takes the evidence.
- **Saves.** Write a fresh continuation checkpoint, snapshot, or checkpoint
  journal with 0.17.0; nothing from 0.16.0 loads.

Known limits carried by this release, each stated in its proposal:

- The knowledge ledger still lives inside the 4 MiB envelope page of a paged
  checkpoint, so a world-scale run cannot prepare one and the continuation
  checkpoint is its save; paging the ledger (E4) is later work
  ([paging](proposals/fiscal-observers-at-scale.md#persistence-hashing-replay-and-formats)).
- A mid-boundary `ScheduleIngress` (the fiscal drain packet's
  `append_ingress`) refreshes every dirty commitment root early, about
  195 ms after a boundary of 56,891 record writes and 0.6 ms in a normal
  drain; deferring the refresh to the boundary's own hashing phase is a
  follow-up
  ([engine findings](proposals/fiscal-observers-at-scale.md#engine-findings-outside-this-package)).
- A publisher that does not read the budget, or reads it and overshoots,
  fails its boundary with `KnowledgeLimitExceeded`; the engine does not cut
  a publication to fit
  ([what can still fail a boundary](proposals/fiscal-observers-at-scale.md#what-can-still-fail-a-boundary)).
- The engine still accepts at load a plugin's declaration of an
  initial-scenario record version as payload-required; only the seal refuses
  it (E-27's remaining item, [releasing](releasing.md)).
- At world scale the continuation checkpoint still grows about 3.8 MB a
  simulated month (172 MB after month 1, 293 MB after month 24, restored in
  58 s): not knowledge or fiscal state, which stay flat, but the engine's
  request index (`RequestIndex`: commands, queued commands, ingress
  provenance), which keeps every accepted command's outcome at about 440
  bytes per command; and the wall time of a simulated month creeps about
  1 s a month after month 5, not yet located (a guess is the seal rebuilding
  the request maps). Both are engine follow-ups.
- The due instant's heap peak, 472 MB for 15.7 MB of payload in the
  allocation-counting build, is not investigated, and the fiscal side of
  that boundary (1.8 s) is above the design's expectation of about 0.6 s.
- A plugin that runs before `canwu-information` in dispatch order and spends
  the whole budget at every same-instant boundary keeps information
  deferring its chunk; no first-party plugin does.
- A part of institution rows cites the office version and the number of
  books it summed, not each ledger version; summing a 6,000-scope office
  costs about 40 ms at its court's due time
  ([coarser rows](proposals/fiscal-observers-at-scale.md#coarser-rows-for-upper-observers)).
- Fiscal report retention clears a closed cycle's figures from the holder
  by default, and the three fiscal knobs are run-bound; an `Interval`
  report shows the state as of its last due boundary; calendar cadences are
  not expressible (`every` is a fixed duration); an ex-holder's withdrawn
  parts and a dead holder's entries never clear, bounded by rebindings and
  deaths; domain-entity report holders stay deferred
  ([risks](proposals/fiscal-observers-at-scale.md#risks-and-open-questions),
  [parked holders](proposals/fiscal-observers-at-scale.md#parked-holders-domain-entity-holders-and-the-report-system-cadence)).
- Several dirty cycles owed at once (about 5,600 parts a cycle on the world
  preset) take more than one boundary by design, through the drain packet
  ([the gate](proposals/fiscal-observers-at-scale.md#the-problem-and-the-gate)).
- The continuation gate proves state equality of the live run and its sealed
  shadow with the run's own plugin registry, not that the public restore and
  replay paths accept the checkpoint or the journal
  ([releasing](releasing.md)).
- Every limit of the 0.16.0 entry that this release does not touch stands:
  a paged restore allocates what the pages describe; a boundary still takes
  a stable copy of plugin components and core maps for phases 1 to 9, and
  `fork` copies every journal; a continuation runtime cannot produce a full
  snapshot, replay journal, checkpoint journal, or paged checkpoint, and its
  keyed-draw ledger and request index grow for the life of the run; what a
  continuation restore verifies without history is covered only by the
  stored `continuation_hash`; R4 is a plugin obligation; the resource,
  production, reference-archive, law, society, and Ming-validator items; the
  per-command transaction checkpoint; and the `Send` runtime's `Sync`
  reliance. The 0.16.0 knowledge limit (superseded records stay in every
  ledger and save; queries cost the holder's whole ledger) is replaced by
  retention and the per-holder entry walk above.

Headline measurements, from the design's profile, the engine package's
probes, and the `fiscal-world-profile` baselines
`benchmarks/baselines/2026-10-16-fiscal-world-world-institution-interval-{elapsed,allocations}.json`
(release builds, one Windows x86-64 machine shared with other builds;
elapsed times show the order of magnitude; the `world` preset is 200
polities, 50,000 scopes, 4,200 institutions, and 4,000 observers, courts at
`Institution` granularity, monthly `Interval` cadence staggered over 30
days):

| Measure | Workload | 0.16.0 | 0.17.0 |
| --- | --- | ---: | ---: |
| Publishing boundary, engine time | synthetic publisher, 64 holders × 16 records × 512 B | 13.7 ms | 9.7 ms |
| Publishing boundary, engine time | 64 holders × 64 records × 512 B | 55.2 ms | 37.9 ms |
| Publishing boundary, engine time | 64 holders × 16 records × 8 KiB | 39.2 ms | 15.0 ms |
| Engine cost per KiB of payload | the same probe | 3.3 µs | 0.7 µs |
| Engine cost per holder entry | 4,000 holders in one boundary | — | 7.8 to 15.4 µs |
| Journal of 1,024 bodies | the same probe | 1.6 ms | 0.1 ms |
| Hashing of 1,024 bodies | the same probe | 4.3 ms | 0.4 ms |
| Initial-version evidence citation | 68,000 initial records (E0) | about 320 µs each | index lookup |
| `knowledge_heads` boundary | `knowledge-ledger-profile`, 2,048 and 16,384 held records | 131 to 152 µs | 120 to 149 µs |
| `publish_boundary` | the same profile | 56 and 58 µs | 49 and 54 µs |
| Snapshot restore | the probe's snapshot | — | about equal (+2 to 9 %, within noise) |
| **Gate: fiscal due instant** | every one of the 4,000 observers due at one instant, owing one dirty cycle: 9,603 bodies and 9,603 entries, 15.67 MB of payload, 10 directives | 62 same-instant drain boundaries, about 3.1 to 4.2 s | **one boundary, no drain**: 2,504 ms settlement (fiscal 1,821 ms, engine 676 ms); heap peak 472 MB and 6.52 M allocator calls in the allocation-counting build |
| **Gate: held knowledge over simulated years** | 24 monthly cycles (open, assess, close, archive) with monthly `Interval` observers | +12,416 records and +65 MB per cycle | flat at 14,138 bodies and entries, 15.12 MB of payload, from month 2 to month 24 |
| Fiscal spread due day | 134 observers due, 304 report records | 56 ms admission, 82 ms settlement, 3 drains (137 assessments) | 43.2 ms settlement, no drain; heap peak 33 MB |
| Fiscal idle boundary | nothing due | — | 0.63 ms |
| Fiscal assess 64 scopes | one batch | — | 8.97 ms |
| Fiscal burst, assess every scope | 50,000 assessments in one boundary | 2,139 ms admission, 4,790 ms settlement, 62 drains | 1,510 ms admission, 4,568 ms settlement (fiscal 3,091 ms, engine 1,457 ms), no report due, no drain |
| Fiscal receipts | 1,024 and 16,384 receipts in one boundary | — | 90.6 ms; 1,693 ms |
| Fiscal close every book | 50,000 books | — | 1,626 ms admission, 5,052 ms settlement |
| Fiscal archive | 256 and 4,096 books | — | 26.6 ms; 228 ms |
| Continuation checkpoint at world scale | after month 1 and month 24 | — | 172 MB and 293 MB (the request index, not knowledge), restored in 58 s |

The hash algorithms are unchanged. The engine version in every checkpoint
hash changes, first-party plugins that take their plugin version from the
crate version report a new one, and the exact engine-version check rejects
0.16.0 saves; retain the 0.16.0 engine to read them.

Version 0.16.0 is a pre-1.0 minor release. Each group of changes has a
proposal that gives its design, invariants, and measurements:

- [knowledge ledger cost and authentication](proposals/knowledge-ledger-cost-and-authentication.md)
  (held knowledge no longer costs a boundary; commitment format 5);
- [fiscal and society limits](proposals/fiscal-and-society-limits.md)
  (fiscal byte budget and owed report parts, the society ingress queue, the
  society transfer settlement knob, auditor appointment);
- [resource refusals without stalls](proposals/resource-refusals-without-stalls.md);
- [production archive volume and lookup](proposals/production-archive-volume.md)
  (also the production refusals, output acknowledgement, and output keys);
- [law, information, and military correctness](proposals/law-information-military-correctness.md);
- [world-scale fiscal state](proposals/world-scale-fiscal.md), phases 1 and 2
  (downstream gaps G-15 and G-16);
- [record store ceiling and cost](proposals/record-store-ceiling-and-cost.md)
  (paged-checkpoint envelope format 5);
- [continuation checkpoint](proposals/continuation-checkpoint.md) (G-61, with
  the keyed-draw ledger, seal-stable evidence identity, sealing with work in
  flight, and compact host parity; checkpoint/evidence-journal format 5);
- [reference archive lookup, seal-stable reference validation, and replay
  profile](proposals/reference-archive-and-replay-profile.md);
- [command admission history index](proposals/command-admission-history-index.md)
  (admission no longer slows with run history);
- [resource root write cost](proposals/resource-root-write-cost.md) (the
  resource root persists as a live root and hot terminal buckets, so a
  boundary reads and writes what it touches);
- [a `Send` runtime](proposals/send-runtime.md) (G-59: the runtime handles
  and their forks are `Send`, so a host saves a fork on a worker thread).

**Same version only.** The owner's policy of 2026-10-14 is that Canwu crates
depend only on the exact same version of each other: every first-party crate
requires `=0.16.0` of every other first-party crate it uses, and a host pins
`canwu-api = "=0.16.0"` and the same version of every extension. Nothing
written by 0.15.0 is read by 0.16.0. There is no migration and no decoding of
an old shape: the exact engine-version check refuses every 0.15.0 snapshot,
checkpoint journal, paged checkpoint, replay journal, evidence segment, and
scenario that records its engine version, and several would also be refused
by their format or schema versions (commitment format 5, checkpoint/journal
format 5, paged envelope format 5, fiscal runtime schema 5, the society queue
head schema 2, production archive blob format 2, and archive directories that
now require `lookup_root`). A scenario built with 0.15.0 types is rebuilt
with the 0.16.0 authoring helpers (`FiscalState::into_records`,
`ProductionState::into_initial_record`). Retain the 0.15.0 engine to read
0.15.0 data.

Formats and schemas that change, each deliberately versioned:

| Item | 0.15.0 | 0.16.0 | What changed |
| --- | --- | --- | --- |
| Snapshot format | 8 | 8 | shape unchanged |
| `COMMITMENT_FORMAT_VERSION` | 4 | 5 | the knowledge root is two sub-roots (`canwu.commitment.knowledge.v2` over an actor sub-root and a records sub-root hashed incrementally in global ID order); the boundary record hash covers every field of the boundary's `knowledge_changes` when there are any, and hashes each domain-record change's `previous` and `current` by their `canwu.domain-record.encoding.v1` digests; the domain-record roots are the page IDs of the new binary pages; every checkpoint hash, `v1:` boundary state commitment, boundary hash, and `boundary_chain` root therefore differs from 0.15.0 |
| Checkpoint/evidence-journal format | 4 | 5 | `SimulationCheckpoint` loses `keyed_draw_reservations` and `keyed_reservation_root`; its dependency and receipt lists no longer name keyed draws; an evidence segment's per-journal cursors may end at different cuts (events, commands, and attempts at the admission cursors, the other journals at their end); segments keep their shape, item encoding, and IDs, and their `format_version` field reads 5 |
| `PAGED_CHECKPOINT_FORMAT_VERSION` | 4 | 5 | the envelope embeds the format-5 checkpoint and names `STATE_PAGE_CODEC` `raw-canonical-v2`: domain-record Patricia nodes and record-value chunk pages are binary pages; a record longer than `STATE_PAGE_VALUE_CHUNK_BYTES` (1 MiB) is cut into content-addressed 1 MiB chunk pages that its leaf names, up to `MAX_PAGED_RECORD_BYTES` (512 MiB); `MAX_STATE_PAGE_BYTES` (4 MiB) still bounds every page; a record-page defect found on load is `invalid_snapshot` (was `invalid_archive`), a missing page stays `state_page_unavailable` |
| Compact checkpoint hash domain | `canwu.compact-checkpoint.v1` | `.v2` | the material loses the keyed reservation root |
| Seal-token hash domain | `canwu.evidence.seal-token.v1` | `.v2` | bumped with the compact checkpoint identity it binds, which the two-phase seal now computes from the runtime's fields |
| Continuation checkpoint | none | format 1 | `ContinuationCheckpoint`, hash domain `canwu.continuation-checkpoint.v1` |
| `authoritative_state_hash` | hash of the retained journals | the commitment-format state hash (`v1:` over the canonical roots) | a value change, not a type change: equal for sealed, unsealed, and restored runs |
| Journal commitments | `blake3::Hasher` | resumable BLAKE3 stream hash | the command, attempt, event, ingress, and draw roots are unchanged values; the workspace requires `blake3 = "1.8"` |
| `FISCAL_RUNTIME_SCHEMA_VERSION` | 2 | 5 | the state is partitioned into the record kinds of `FiscalRecordKind` (`root`, `archive`, `office`, `ledger`, `jurisdiction`, `observer`, `directory`, `index`, `report-queue`) beside the create-only `catalog`, all in the `canwu.fiscal` namespace; `canwu.fiscal:state` is gone |
| `fiscal_report` knowledge schema | 2 | 4 | lines on each binding's observer record, parts of 16 scope rows per cycle slot, cycles and `withdrawn` in the summary; versions 1 to 3 are no longer registered |
| Fiscal archive objects | none | blob format 1 | `canwu.fiscal.archive.*` namespaces: blob, membership page, temporal page, index directory with `lookup_root`, and lookup page in the resource page format |
| Society `SocietyIngressQueue` | schema 1 | schema 2 | `entries` becomes `queued` and `batches`; the new record kind `canwu.society:ingress-batch` (schema 1, `SocietyIngressBatch`) holds the entries; the cohort exchange ledger keeps schema 1 and gains the outcome codes `queue_full` and `insufficient_source` |
| `RESOURCE_STATE_FORMAT_VERSION` | 2 | 3 | the root persists as its live root `resource:runtime:v1` (payload `ResourceLiveRootV1`, the state without its hot terminal records, which the new field `hot_terminal`, a `ResourceHotTerminalLedgerV1`, counts) and one record per hot terminal bucket; the byte cap is measured on the live root plus the hot terminal entries; the retention acknowledgement payload gains a `handle` form beside `receipt`; the internal ingress `resource_deferred_packet_v1` is new; `production_output_ack_v1` gains `settled_at`; an archive commit packet may select 16,384 keys |
| Resource hot terminal bucket | none | format 1 | the new record kind `canwu.resource` `hot-terminal` (`resource:hot-terminal:{bucket}`, payload `ResourceHotTerminalBucketV1`, `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION` 1, entries in ascending key order); a run holds up to one record per bucket, as many buckets as the candidate budget rounded up to a power of two |
| Resource archive source root | `canwu.resource.archive-source-root.v1` | `.v2` | the digest a commit names covers the state revision, the admitted sequence, the number of hot terminal records, and the archive head instead of the candidate index, so blob, retention handle, and directory ids differ from 0.15.0 while their shapes are unchanged; a directory may list 64 blobs |
| Production root and archive | — | — | `ProductionArchiveHeadStateV1` gains `archived_receipt_count` and `receipt_sequence`, the maintenance receipt gains `retention_handle_id`, `archived_receipts`, and `settled_at`, `ProductionExecution` gains `output_settled_at`, the archive directory gains `lookup_root` and `archived_receipt_count`, blobs gain `receipts` and `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` 2, the commit packet gains `selected_receipts` and `lookup_root`, the output acknowledgement gains `settled_at`, and `canwu.production.archive.lookup-page` is a new object kind |
| Legal plan and coordinator shard | — | — | `LawBudgets::max_provider_packets` (default 4,096) changes every compiled plan's content hash; the coordinator shard gains `provider_packets` |
| Information records | 12 schemas | 13 | the create-only `DelegatedAuthority` record (`canwu.information/delegated_authority`); the finalization packet names its chunk and becomes internal |
| Package archive (force-supply and economy reference) | — | — | the directory gains `lookup_root`, so directory IDs change; lookup pages are a new object kind under `canwu.force-supply-reference.archive.lookup-page` and `canwu.economy-reference.archive.lookup-page` |

Nine plugin semantic identities differ from 0.15.0: `canwu-society` (whose
hash now also depends on its transfer settlement mode), `canwu-fiscal`,
`canwu-resource`, `canwu-production`, `canwu-law`, `canwu-information`,
`canwu-military`, and the `canwu-force-supply-reference` and
`canwu-economy-reference` plugins. The proposals name no change to the other
first-party plugins' descriptors. As with any version change, the engine
version in every checkpoint hash changes and first-party plugins that take
their plugin version from the crate version report a new one.

New and changed public contracts, by crate:

- `canwu-sim`, re-exported by `canwu-api`:
  - `DomainRecordChange::previous` is `Option<Arc<DomainRecord>>` and
    `current` is `Arc<DomainRecord>`; the serde form is unchanged. Field reads
    work through `Deref`; code that builds a change wraps the records, and
    code that edits one uses `Arc::make_mut`. Source-incompatible.
  - In `canwu-knowledge`, re-exported by `canwu-sim` and `canwu-api`:
    `KnowledgeSnapshot::records` and `GenericKnowledgeLedger::records` are
    `HolderLedgers` (a persistent map of `HolderLedger`s with a derived index
    of current records by kind and subject), and `for_holder` returns
    `Option<&HolderLedger>`. The read methods keep their names and shapes,
    but no iterator of either implements `DoubleEndedIterator`: `.rev()`,
    `next_back`, and `rfind` do not compile; read the newest record with
    `last_key_value` or `last_record_id`. Build ledgers with
    `HolderLedgers::new`, `insert`, `extend`, or `collect`; edit a record by
    cloning, changing, and inserting it again. New: `HolderLedgers`,
    `HolderLedger`, `HolderLedgersIter`, `HolderRecordsIter`, `RecordsById`,
    `CurrentRecords`, `HolderLedger::current_records`, `is_current`,
    `is_superseded`, `HolderLedgers::record`, `records`, `records_after`,
    `record_count`, `last_record_id`, and `ptr_eq`. The encoded ledger is
    byte for byte the 0.15.0 entry list; decoding refuses a holder entry
    without records. Source-incompatible.
  - In `canwu-decision`, `PersistentDecisionLog::iter` and `ordinals` return
    `impl ExactSizeIterator` and `PersistentDecisionLogIter` no longer
    implements `DoubleEndedIterator`. Source-incompatible for code that
    walked a decision log backwards; no code in the workspace did.
  - `ErrorCode` is `#[non_exhaustive]` and gains `HistoryUnavailable`, which
    `checkpoint`, `prepare_paged_checkpoint`, `snapshot_with_segments`, and
    `replay_journal_with_segments` return on a continuation-restored run.
    Source-incompatible for exhaustive matches, once.
  - `KeyedDrawReservation` and the two `SimulationCheckpoint` fields are
    removed; `canwu-api` never re-exported the type.
  - `ContinuationCheckpoint` (`CONTINUATION_CHECKPOINT_FORMAT_VERSION` 1),
    `Canwu::continuation_checkpoint()` and
    `CompactedCanwu::continuation_checkpoint()`, which return the checkpoint
    with its `continuation_hash`, and
    `CompactedCanwu::from_continuation_checkpoint`,
    `from_continuation_checkpoint_with_plugins`,
    `from_continuation_checkpoint_verified(checkpoint, expected_hash,
    plugins)`, and the JSON forms, with the carried types
    (`JournalFrontiers`, `UnadmittedEvidence`, `PinnedEvidenceRecords`,
    `PluginIngressProvenanceFact`, `CurrentRecordVersion`, `KeyedDrawEntry`,
    `RequestIndex`, `HistoryFlags`, `EvidenceTimes`, `EvidenceTimeRun`).
    `CompactedCanwu::continuation_base()` returns the base cut and hashes of a
    continuation-restored run, or `None`. Additive.
  - `CompactedCanwu` and `CompactedSimulation` gain the host reads and entry
    points of `Canwu` whose meaning does not need full history:
    `set_plugin_archive_object_provider`, `plugin_archive_object`, `fork`
    (keeping the committed seal tokens), `viewer`, `viewer_for_actor`,
    `viewer_context`, `admin_query_knowledge`, `explain`,
    `authoritative_state_hash`, `run_manifest_hash`, `plugin_descriptors`,
    `evidence_exists`, `evidence_time`, `domain_record_version`,
    `domain_record_version_evidence_exists`,
    `current_domain_record_version`, `domain_records`, `domain_record_page`,
    `evidence_cursor`, and the retained-tail `boundaries`, `events`,
    `commands`, `command_attempts`, `ingress_log`, and `random_draws`.
    Additive.
  - `replay_stable_domain_record_version` has a host form on `Simulation`,
    `CompactedSimulation`, `Canwu`, and `CompactedCanwu`: the body and
    establishment time of a record's committed current version or of an
    initial-scenario version, `None` for any other. Additive.
  - `SimulationView` gains the read-only `plugin_ingress_payload_hash` (the
    canonical hash of a packet the boundary admits, under a caller-supplied
    domain), `knowledge_holder_accepts_publication` (the exact holder rule
    the engine applies to a `PublishKnowledge` directive, at the same state),
    `ingress_is_declarable` (whether an ingress record is queued or admitted
    by the boundary being settled, alike in every run), and
    `can_schedule_ingress` (false in a run that holds direct command history,
    where a scheduled packet would fail the boundary). Additive.
  - `Simulation::replay_from_journal_with_boundary_profiles(plugins, journal,
    archive_provider, on_profile)` and the same function on `Canwu` replay
    with profiling on from the first recorded boundary and hand each
    `BoundaryProfile` to `on_profile` as the boundary settles; the returned
    runtime has profiling off. `BoundaryProfile` gains `engine`, one
    `BoundaryEngineTiming { phase, elapsed_micros }` per `BoundaryEnginePhase`
    (`Admission`, `SystemDispatch`, `Staging`, `Commit`, `Knowledge`,
    `Journal`, `Hashing`; `BoundaryEnginePhase::ALL` is a slice and the enum
    is non-exhaustive) and `engine_micros(phase)`; the handlers and the engine
    phases partition `total_micros` to within one microsecond per listed
    value. Additive, except that a struct literal of `BoundaryProfile` must
    name `engine`.
  - `MAX_PAGED_RECORD_BYTES` (512 MiB) and `STATE_PAGE_VALUE_CHUNK_BYTES`
    (1 MiB) are new; `STATE_PAGE_CODEC` is `raw-canonical-v2`;
    `PAGED_CHECKPOINT_FORMAT_VERSION` is 5; a live record above the ceiling
    makes `state_pages`, `missing_state_pages`, and
    `prepare_paged_checkpoint` fail with `value_out_of_range`, which is not a
    corrupt page.
  - `validate_directives` refuses with `InvalidPayload` a
    `SystemDirective::Schedule` that wraps `EnqueuePluginIngress` at any
    depth, and the snapshot and continuation loaders refuse scheduled work
    holding one. `EnqueuePluginIngress` takes its own delay, which gives the
    same due time. No first-party extension scheduled one.
- `canwu-api`:
  - `pub trait CanwuRun`, implemented by `Canwu` and `CompactedCanwu`: `time`,
    `revision`, `checkpoint_hash`, `entity_exists`, `domain_record`,
    `domain_records` (a boxed iterator), `current_domain_record_version`,
    `domain_record_version_evidence_exists`,
    `replay_stable_domain_record_version`, `evidence_cursor`,
    `boundaries_between`, `boundary_schedule_horizon`,
    `enqueue_plugin_ingress`, `enqueue_permitted_plugin_ingress`, and
    `admin_query_knowledge`. It is a read-and-ingress contract that settles
    nothing and requires neither `Send` nor `Sync`.
  - `Canwu`, `CompactedCanwu`, `Simulation`, `CompactedSimulation`, and every
    fork of them are `Send` ([a `Send` runtime](proposals/send-runtime.md));
    `Sync` is not promised, although nothing the handles hold today has
    interior mutability. The run holds its plugin archive provider as
    `Arc<dyn PluginArchiveObjectProvider + Send + Sync>`, and a fork shares
    it, so `set_plugin_archive_object_provider` on all four handles,
    `replay_from_journal_with_archive_provider`, and
    `replay_from_journal_with_boundary_profiles` take that type instead of
    `Rc<dyn PluginArchiveObjectProvider>`; so do the three
    `canwu_resource::*_with_archive_store` restores (`Arc<dyn
    ResourceArchiveStore + Send + Sync>`), the three
    `canwu_production::*_with_archives` restores (both stores), and the three
    force-supply restore helpers. The bound is on the holder, not a
    supertrait: a provider or store a run keeps is `Send + Sync`, one lent
    for a call (`&dyn Trait`, a `SimulationView` passed as a provider) is
    not constrained. `GrainHarness` keeps its store behind mutexes and is
    `Send`; its `archive_store()` returns an `Arc`. A host passes
    `Arc::new(store)` where it passed `Rc::new(store)` and moves `RefCell`
    maps in a held store to `Mutex` or `RwLock`. No format, hash, or replay
    input changes. Source-incompatible.
    `canwu_api::typed_domain_record(run, reference)` is the typed record read
    over it. Additive.
  - Every public extension function whose first parameter was `&Canwu` or
    `&mut Canwu` and that uses only those reads and canonical ingress now
    takes `&H` or `&mut H` with `H: CanwuRun + ?Sized`; callers that pass a
    `Canwu` compile unchanged. The inventory is in the continuation proposal
    (Part F): the resource, fiscal, law, military, production, movement,
    economy-reference, force-supply-reference, and Ming fiscal reference
    enqueue, finalize, state, report, and witness helpers. Functions that read
    history or exact version bodies keep `Canwu`: the restore and replay
    wrappers, the technology, production, society, and historical research
    validators, the force-supply restore audits, the Ming reference sample
    cycle and trace, and the reference world's `snapshot`.
- `canwu-society`:
  - `TransferSettlement` and `SocietyPlugin::with_transfer_settlement(mode)`
    choose how a settlement checks the cohort transfers due at it. `Batch`,
    the default for `SocietyPlugin::DAILY`, `SocietyPlugin::default()`, and
    `with_settlement_cadence`, checks every due transfer against the state at
    the start of the settlement and applies the ones that still fit in
    admission order, each to the state the earlier ones left; a transfer
    whose cohorts an earlier settlement changed after it was admitted settles
    as `stale_source`, and one whose quantity no longer fits its source
    cohort as `insufficient_source`
    (`COHORT_TRANSFER_INSUFFICIENT_SOURCE`). `OneByOne` is the 0.15.0 rule:
    each due transfer is checked against the state the earlier transfers of
    the same settlement left, in operation-ID order, so of the due transfers
    that share a cohort one completes and the others settle as
    `stale_source`. The mode is part of the plugin identity, so a run is
    restored and replayed only with a plugin of the same mode
    (`PluginManifestMismatch` otherwise). `SocietyPlugin::transfer_settlement`
    reads it. `SocietyPlugin` gains a private field and stays `Clone`.
  - The owner-side ingress queue is a head record (`SocietyIngressQueue`
    with `queued` and `batches` in place of `entries`, which is
    source-incompatible) and one `SocietyIngressBatch` record per admitting
    boundary (`SocietyIngressBatchRecord`, `society_ingress_batch_reference`);
    `society_ingress_queue_entries` reads the waiting packets in admission
    order, and `SocietyIngressQueue::empty` builds an empty head. A packet
    that finds the queue full is refused by the boundary that admits it, with
    a terminal `queue_full` outcome in the cohort exchange ledger
    (`SOCIETY_INGRESS_QUEUE_FULL_REJECTION`) and one event; the
    `revise_society_pressure` command is refused at admission while the
    queue is full, as a recorded `ValueOutOfRange` rejection.
- `canwu-resource`:
  - `RESOURCE_INGRESS_SKIPPED_EVENT` (`canwu.resource.ingress_skipped.v1`),
    `ResourceIngressSkipReasonV1` (`operation_key_taken`,
    `reserved_operation_key`, `failed_settlement_checks`, `archive_backlog`,
    `reserved_capacity`, `root_limit`; `is_capacity` is true for the last
    three), `ResourceIngressSkipV1` with `from_event` and `deferred_until`,
    `RESOURCE_DEFERRED_INGRESS` (`resource_deferred_packet_v1`, internal),
    `ResourceLimitsV1::MAINTENANCE_STATE_BYTE_RESERVE` (64 KiB) and
    `operation_state_bytes`, and `enqueue_resource_completion_expiry_tick`.
    Additive; `RoomShortage` stays internal.
  - The lookup-index functions take key digests and are public, so another
    archive can keep an index in the same format:
    `prepare_resource_archive_lookup_entries`,
    `find_resource_archive_lookup_entry`,
    `verify_resource_archive_lookup_entries`,
    `collect_resource_archive_lookup_pages`, and
    `audit_resource_archive_lookup_index` with `ResourceArchiveAuditEntry`.
    `MAX_PRODUCTION_OUTPUT_BATCH_CREDITS` (64) and
    `ResourceState::production_output_batch_can_fit` are new. Additive.
  - `ResourceState::apply_operation` measures room on the result, so it
    settles some operations 0.15.0 refused for room, refusals in particular;
    its `LimitExceeded` messages for room changed. `enqueue_resource_allocation`
    refuses a requester that is not an entity of the run (`EntityNotFound`).
    `finalize_resource_archive_retention` reads the disposition from the
    state-side retention handle and succeeds after a later commit archived
    the receipt.
  - The root persists in parts ([resource root write
    cost](proposals/resource-root-write-cost.md)). New: `ResourceLiveRootV1`,
    `ResourceHotTerminalLedgerV1`, `ResourceHotTerminalEntryV1`,
    `ResourceHotTerminalBucketV1`, `ResourceHotTerminalBucketRecord`,
    `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION`,
    `resource_hot_terminal_bucket_reference`,
    `resource_hot_terminal_bucket_count`, `resource_hot_terminal_bucket`,
    `resource_hot_terminal_state_key`, the readers `ResourceRootReader`,
    `resource_root_in_view(view, keys)` (the live root with the hot terminal
    records the keys name and their closures), and
    `whole_resource_root_in_view` (every bucket), `ResourceState::{
    into_records, from_records, hot_terminal_records, hot_operation_outcomes,
    hot_terminal_records_attached, refresh_hot_terminal_ledger}`, the field
    `ResourceState::hot_terminal`, and `ResourceLimitsV1::MAX_OPERATION_OUTCOMES`.
    Breaking: `ResourceRuntimeRecord::Payload` is `ResourceLiveRootV1`, so
    code that decoded the root and read a hot terminal record from it no
    longer compiles; a boundary system or command handler of another plugin
    reads the root through the readers and declares the read of
    `resource_hot_terminal_state_key()` beside the live root's;
    `ResourceState` gains a field (struct literals break);
    `ResourceState::into_record` refuses a root that holds hot terminal
    records (use `into_records`); `prepare_resource_archive` refuses a
    partial root; `archive_source_root` has a new definition;
    `ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES` rises from 4,096 to 16,384,
    `MAX_RESOURCE_ARCHIVE_COMMIT_PAGES` from 16 to 64
    (`MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS` 16,384), and the hard maximum of
    `max_operation_outcomes` from 4,096 to 16,384 (the canonical values stay
    256 and 8,192). `resource_state` reads the whole root from `Canwu` and
    `CompactedCanwu`. A fixture that places candidates in the maps directly
    calls `refresh_hot_terminal_ledger`. In `canwu-force-supply-reference`,
    `from_force_supply_snapshot_json`, `from_force_supply_checkpoint_journal`,
    and `replay_force_supply_from_journal` take the archive provider and
    attach it before they validate, so they compare every resource outcome a
    force runtime cites, hot or archived; `validate_force_supply_runtime`
    compares the hot ones only and
    `validate_force_supply_runtime_with_archive_store` reads through the
    attached provider. The provider is an
    `Arc<dyn PluginArchiveObjectProvider + Send + Sync>`. Source-incompatible.
- `canwu-production`:
  - `ProductionState::prepare_production_archive(candidate_limit, store)`
    takes the archive store (`()` is the absent store). `MAX_ARCHIVE_PAGE_ENTRIES`
    falls from 512 to 64, `MAX_ARCHIVE_PREPARE_CANDIDATES` from 2,048 to
    1,024 (a commit can now carry that many), `MAX_ARCHIVE_OBJECTS_PER_BATCH`
    rises from 1,024 to 8,192 and `MAX_ARCHIVE_BYTES_PER_BATCH` from 16 MiB
    to 64 MiB; `MAX_ARCHIVE_COMMIT_PAGES` (16) is new.
    `PreparedProductionArchiveBatchV1` gains `selected_receipts`,
    `additional_pages`, `lookup_pages`, `superseded_lookup_pages`,
    `validate`, and `selected_count`; `VerifiedProductionArchiveCommitV1`
    gains `selected_receipts`, `lookup_root`, `validate`, and
    `selected_count`. New: `PreparedProductionArchivePageV1`,
    `ProductionArchivedRecordV1`, `PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE`,
    `PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION`,
    `production_archive_lookup_key_digest`,
    `archived_production_terminal_record`, and
    `live_production_archive_lookup_pages`;
    `ProductionTerminalArchiveKeyV1::ArchiveMaintenanceReceipt` is a new key
    kind. Source-incompatible.
  - `ProductionOutputAcknowledgement` carries the required `settled_at`;
    `acknowledge_output` requires the execution's pinned `output_source` to be
    set and equal to the acknowledgement's source, and every outcome's
    request digest to commit to `settled_at`. `enqueue_production_archive`
    refuses a batch that differs from what the current root and the store
    derive; `acknowledge_production_archive_retention` is a no-op for a
    handle the root does not hold. A process may declare at most 64 outputs
    (was 128). The events `canwu.production.ingress_refused.v1` and
    `canwu.production.output_ack_refused.v1` are new.
- `canwu-fiscal` (the world-scale fiscal package on top of the fiscal and
  society package):
  - `FiscalState` is the logical and authoring model: `root` (`FiscalRoot`),
    `archive` (`FiscalArchiveHeadV1`), `offices` (`FiscalOffice`, by
    `fiscal_office_key`), `ledgers` (`FiscalScopeLedger`, one per scope
    binding, each with one `FiscalCycleBook` per hot accounting cycle),
    `jurisdictions` (`FiscalJurisdiction`), `observers` (`FiscalObserver`),
    and `report_queue`, with the `add_*` and `remove_observer` authoring
    helpers, `validate`, `into_records(&catalog)` (which derives every
    derived field and partitions the state into records), and
    `from_records`. `audit_fiscal_records(&run)` and
    `audit_fiscal_record_set(records)` check that a run's records are exactly
    the partition of a valid state; activation runs the audit on every
    scenario and restored snapshot. `load_fiscal_state` assembles the state
    at a cost proportional to the fiscal records. `fiscal_root_reference`,
    `fiscal_office_reference`, `fiscal_ledger_reference`,
    `fiscal_jurisdiction_reference`, `fiscal_observer_reference`, and
    `fiscal_archive_reference` name single records. `FiscalStateRecord`,
    `fiscal_state_reference`, `FiscalState::into_record`,
    `compute_aggregates`, `recompute_derived`, `compute_projections`,
    `FiscalState::report_plan`, `FiscalReportPlan`, `FiscalActionOutcome`,
    `MAX_FISCAL_ACTION_OUTCOMES`, `MAX_FISCAL_STATE_JSON_BYTES`,
    `MAX_FISCAL_REPORT_PLAN_BYTES`, `MAX_FISCAL_RUNTIME_BINDINGS`,
    `MAX_FISCAL_ASSESSMENTS`, `MAX_FISCAL_EXECUTION_REQUESTS`,
    `MAX_FISCAL_EXECUTION_RECEIPTS`, `MAX_FISCAL_REPORT_PARTS`,
    `FISCAL_REPORT_FACTS_PER_PART`, `FiscalStrategicAggregate` as state, and
    the two derived boundary systems are removed; `compute_projection(state,
    observer_id, at)` derives one observer's projection. The flat maps of
    assessments, remissions, requests, receipts, audits, adoptions, scope
    bindings, and outcomes are read through `FiscalState::assessments()` and
    the other iterators, `ledger`, `scope_binding(s)`, and `books`.
  - The command payload is a `FiscalActionBatch { authority_binding_id,
    entries }` of 1 to `MAX_FISCAL_BATCH_ENTRIES` (4,096) `FiscalActionEntry
    { action_id, expected_revision, action }` values
    (`MAX_FISCAL_BATCH_JSON_BYTES`, 4 MiB; `FiscalActionBatch::single` makes a
    batch of one); `FiscalActionRequest` is no longer public (it is the
    plugin's internal per-entry form) and `expected_procedure_revision` is
    gone. Every action has a `FiscalActionTarget` (`Ledger`, `Office`,
    `Jurisdiction`, or `Observer`) whose own revision it names;
    `fiscal_action_target`, `fiscal_target_revision`, and
    `fiscal_recent_outcome` are the host reads. `GrantRemission`,
    `AuthorizeExecution`, and `RecordAudit` gain `scope_binding_id`; the new
    variants are `CloseAccountingCycle`, `RebindObserver`, `RemoveObserver`,
    `NominateAuditor`, `PetitionAuditorRemoval`, and
    `DecideAuditAppointment` (`FiscalAppointmentDecision`);
    `FiscalIssuerRole` gains `ListedActor`. Book objects gain
    `source_action_id`. `FiscalSettledAction::from_summary` and `from_events`
    read outcomes back from `canwu.fiscal.action_settled.v1`
    (`FISCAL_ACTION_SETTLED_EVENT`). Source-incompatible.
  - Admission refuses an action ID with an outcome in its target's ring of
    `FISCAL_RECENT_OUTCOMES` (8) (`IdempotencyConflict`), a revision above
    the target's (`FISCAL_REVISION_UNKNOWN`), and one at or below the
    target's outcome floor (`FISCAL_REVISION_EXPIRED`), each as
    `ValueOutOfRange`; it refuses a whole batch for an inadmissible entry,
    naming its index, and for one action ID named twice for one target.
    The limits, each a recorded rejection: `MAX_FISCAL_ACTIONS_PER_BOUNDARY`
    rises from 64 to 65,536 (`FISCAL_BOUNDARY_ACTION_LIMIT`);
    `MAX_FISCAL_LEDGER_WRITES_PER_BOUNDARY` (65,536) and
    `MAX_FISCAL_ACTIONS_PER_RECORD_PER_BOUNDARY` (64,
    `FISCAL_RECORD_ACTION_LIMIT`), `MAX_FISCAL_PARTITION_KEYS` (4,
    `FISCAL_PARTITION_KEYS_EXHAUSTED`), `MAX_FISCAL_HOT_BOOKS_PER_LEDGER`
    and `MAX_FISCAL_HOT_CYCLES_PER_OFFICE` (64, `FISCAL_HOT_BOOKS_EXHAUSTED`),
    and the record byte budgets `MAX_FISCAL_LEDGER_RECORD_BYTES` (256 KiB)
    and `MAX_FISCAL_RECORD_BYTES` (1 MiB for an office or jurisdiction), each
    held at settlement less `FISCAL_RECORD_RING_RESERVE_BYTES` (4 KiB)
    (`FISCAL_RECORD_BUDGET_EXHAUSTED`, which replaces
    `FISCAL_STATE_BUDGET_EXHAUSTED`). Other new constants:
    `MAX_FISCAL_SCOPE_BINDINGS` (1,048,576),
    `MAX_FISCAL_AUTHORITY_BINDINGS_PER_OFFICE` and
    `MAX_FISCAL_AUDIT_BINDINGS_PER_OFFICE` (256), `MAX_FISCAL_OBSERVERS`
    (65,536, was 64), `MAX_FISCAL_VISIBLE_INSTITUTIONS` and
    `MAX_FISCAL_OBSERVERS_PER_INSTITUTION` (4,096), `MAX_FISCAL_OBSERVER_ROWS`
    (16,384), per-book caps (`MAX_FISCAL_REMISSIONS_PER_BOOK`,
    `MAX_FISCAL_EXECUTION_REQUESTS_PER_BOOK`, `MAX_FISCAL_AUDITS_PER_BOOK`
    256, `MAX_FISCAL_EXECUTION_RECEIPTS_PER_BOOK` 1,024,
    `MAX_FISCAL_ADOPTIONS_PER_LEDGER` 64), `FISCAL_REPORT_ROWS_PER_PART` (16),
    `MAX_FISCAL_REPORT_PARTS_PER_CYCLE` (1,024),
    `MAX_FISCAL_REPORT_CYCLE_SLOTS` (64),
    `FISCAL_REPORT_QUEUE_PAGES` (4,096), `FISCAL_REPORT_QUEUE_CYCLES` (16),
    `FISCAL_REPORT_QUEUE_PARTS` (64), `FISCAL_DIRECTORY_BUCKETS` (4,096),
    `FISCAL_INDEX_PAGE_SCOPES` (1,024), `MAX_FISCAL_CATALOG_REGIONS` (65,536,
    was 1,024), and `MAX_FISCAL_CATALOG_COVERAGE_CELLS` (1,048,576, was
    65,536). The stable reasons `FISCAL_CYCLE_CLOSED`,
    `FISCAL_CYCLE_ARCHIVED`, and `FISCAL_OBSERVER_REMOVED` are new.
  - Receipts come as `fiscal_execution_receipts_v1` packets of up to
    `MAX_FISCAL_RECEIPTS_PER_PACKET` (4,096) through
    `enqueue_execution_receipts(run, due_at, &[packet])`, which replaces
    `enqueue_execution_receipt`; `FiscalExecutionReceiptPacket` and
    `FiscalExecutionEvidence` gain `scope_binding_id`. Every refusal of a
    receipt or a historical-context change is one
    `canwu.fiscal.ingress_rejected.v1` event
    (`FISCAL_INGRESS_REJECTED_EVENT`) whose summary ends with a stable
    reason: `FISCAL_INGRESS_MALFORMED_REJECTION` (`malformed_payload`),
    `FISCAL_INGRESS_BUDGET_REJECTION` (`state_budget_exhausted`),
    `FISCAL_INGRESS_INVALID_REJECTION` (`invalid_packet`),
    `FISCAL_INGRESS_ORIGIN_REJECTION` (`unauthorized_origin`),
    `FISCAL_RECEIPT_REQUEST_UNKNOWN`, `FISCAL_RECEIPT_CYCLE_CLOSED`,
    `FISCAL_RECEIPT_EVIDENCE_COUNT`, `FISCAL_RECEIPT_EVIDENCE_KIND_UNAPPROVED`,
    `FISCAL_RECEIPT_EVIDENCE_NOT_CURRENT`, `FISCAL_RECEIPT_CLAIM_MISMATCH`,
    `FISCAL_RECEIPT_QUANTITY_EXCEEDED`, `FISCAL_RECEIPT_OPERATION_REUSED`,
    `FISCAL_RECEIPT_EVIDENCE_REUSED`, `FISCAL_RECEIPT_ID_CONFLICT`,
    `FISCAL_RECEIPT_BOUNDARY_LIMIT`, and `FISCAL_CONTEXT_OUTSIDE_PACK`. The
    action packet `fiscal_action_v1` is internal ingress, so
    `enqueue_plugin_ingress` refuses it with `InvalidAuthority`.
  - Auditor appointment: `FiscalAppointmentPolicy` (`appointer`,
    `nominators`, `petitioners`, `appoints_without_nomination`,
    `removes_without_petition`), `FiscalAppointmentParty`,
    `FiscalAuditProposal`, `FiscalAuditProposalKind`,
    `FiscalProposalResolution`, `FiscalProposalOutcome`, `FiscalProposalRef`,
    `FiscalState::add_appointment_policy` and `add_audit_proposal`,
    `MAX_FISCAL_APPOINTMENT_PARTIES` (32),
    `MAX_FISCAL_PENDING_PROPOSALS_PER_PARTY` (4),
    `MAX_FISCAL_RESOLVED_PROPOSALS_PER_POLICY` (64), and the reasons
    `FISCAL_APPOINTMENT_POLICY_MISSING`, `FISCAL_ISSUER_NOT_APPOINTER`,
    `FISCAL_ISSUER_NOT_LISTED`, `FISCAL_NOMINATION_REQUIRED`,
    `FISCAL_PETITION_REQUIRED`, and `FISCAL_PROPOSAL_NOT_PENDING`.
    `FiscalAuditBinding` gains `nomination`; `FiscalAuditFinding` gains
    `appointed_by` and `nomination`. `RebindAudit` keeps its 0.15.0 shape and
    behaviour only where the policy makes the audited institution its own
    appointer and lets it act without a nomination, a petition, or both.
  - Observers and reports: `FiscalObserverBinding::actor` is optional (a
    government holds a report with no actor), and the binding gains
    `controlled_by`, `rebound_by`, and `removed`. `fiscal_reports(&viewer)`
    returns one `FiscalReport` per binding whose report the viewer's holder
    holds; `fiscal_reports_of_holder(run, holder)` reads any holder as a
    trusted host; `FiscalReport` keeps `projection` and gains `pending`
    (the parts not current, by cycle) and `omitted_cycles`, the summary
    record lists the cycles it shows and marks a `withdrawn` report,
    `FiscalProjection::actor` is optional, and a `FiscalReportFact` names
    its `scope_binding_id` and `accounting_cycle_id` and is labelled
    `cycle:row:fact`. `FISCAL_REPORT_DRAIN_INGRESS`
    (`fiscal_report_drain_v1`, internal) is the drain packet.
  - The fiscal archive: `FiscalState::prepare_fiscal_archive(book_limit,
    store, sealed_cut)`, `PreparedFiscalArchiveBatchV1` with
    `store_and_verify` and `validate`, `VerifiedFiscalArchiveCommitV1`,
    `enqueue_fiscal_archive(run, prepared, store, sealed_cut)`,
    `finalize_fiscal_archive_retention(run, store, receipt)`,
    `FiscalArchiveIngressReceiptV1`, `archived_fiscal_record(state, store,
    key)`, `audit_fiscal_archive(store, state)`,
    `live_fiscal_archive_lookup_pages`, `fiscal_archive_lookup_key_digest`,
    `FiscalArchiveStore` (`()` holds nothing), `FiscalArchiveError` (with
    `UnsealedCitations` and `Backpressure`), `FiscalArchiveKeyV1` (`Book`,
    `InstitutionTotals`, `ArchiveMaintenanceReceipt`), the archived record
    and object types, the ingress types `fiscal_archive_commit_v1`
    and `fiscal_archive_retention_v1`, the event
    `canwu.fiscal.archive_maintenance.v1`, the `FISCAL_ARCHIVE_*` namespaces,
    `FISCAL_ARCHIVE_BLOB_FORMAT_VERSION` (1),
    `MAX_FISCAL_ARCHIVE_RECORDS_PER_BLOB` (64),
    `MAX_FISCAL_ARCHIVE_BLOBS_PER_COMMIT` (64),
    `MAX_FISCAL_ARCHIVE_COMMIT_RECORDS` (4,096), and
    `MAX_FISCAL_ARCHIVE_PENDING_HANDLES` (64). `canwu-fiscal` depends on
    `canwu-resource` for the lookup-index functions only; no resource type
    appears in the fiscal API. Every host helper takes any `CanwuRun`.
- `canwu-law`: `LAW_INGRESS_REJECTED_EVENT`, `LAW_PROPOSAL_REJECTED_EVENT`,
  `LegalProposalRejection`, `LegalProviderPacket`,
  `LEGAL_PROVIDER_PAYLOAD_DOMAIN`, `LawBudgets::max_provider_packets`,
  `LegalRuntime::provider_packets`, and `LegalBoundaryResult::{
  rejected_proposals, deferred }` are new; `LegalRuntime::settle_boundary` no
  longer fails on a per-boundary budget or on a passed final stage whose
  adoption guard fails (it settles a slice, reports `deferred`, and the
  caller settles again); `LegalRuntime::record_publicity` marks the
  proposal's procedure for the next settlement.
- `canwu-information`: `INFORMATION_REJECTION_EVENT`, `DelegatedAuthority`,
  `DelegatedAuthorityPayload`, and `delegated_authority_reference` are new;
  `information_record_schemas` returns 13 schemas; the finalization ingress
  is internal.
- `canwu-military`: no API change; the semantic hash changes because every
  operation-keyed draw now cites the admitted packet that carries its
  command or tick.
- `canwu-force-supply-reference` and `canwu-economy-reference` (not
  published): `PackageArchiveDomainV1` gains `lookup_namespace`,
  `PackageArchiveIndexDirectoryV1` gains `lookup_root`,
  `PreparedPackageArchiveBatchV1` gains `lookup_pages` and
  `superseded_lookup_pages`; `prepare_package_archive`,
  `prepare_force_archive`, and `prepare_economy_archive` take the archive
  store; `extend_archive_reachability` takes the head and the pending roots
  separately; `FORCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE`,
  `ECONOMY_ARCHIVE_LOOKUP_PAGE_NAMESPACE`, `package_archive_lookup_key_digest`,
  `package_archive_commit_room`, and `impl PackageArchiveStore for ()` are
  new; `enqueue_force_archive` and `enqueue_economy_archive` refuse, before
  anything is queued, a commit the root and the queued commits leave no
  receipt or handle room for (`archive_backpressure`).
- `canwu-ming-fiscal-reference` (not published):
  `validate_ming_fiscal_reference<R: CanwuRun + ?Sized>(&R)` takes either
  handle and reads only seal-stable state; `close_ming_fiscal_sample_cycle`
  and `archive_ming_fiscal_books` are new; `enqueue_reference_execution_result`
  and `reference_execution_evidence_version` take any `CanwuRun`.

The source-incompatible changes are the `DomainRecordChange` fields, the
knowledge ledger types and their forward-only iterators, the decision-log
iterators, the non-exhaustive `ErrorCode`, the removed keyed reservations, the
`SocietyIngressQueue` fields and the new `SocietyPlugin` field, the production
archive signatures, constants, and record fields, the whole fiscal state and
action API, and the reference package archive signatures. The release is
therefore a minor version.

Version 0.16.0 also changes these behaviours, which are visible to existing
code and runs:

- **An expected refusal never fails a boundary.** Across the extensions a
  refusal of host input is now a recorded rejection, a skipped packet with an
  event, or a deferral, never a failed boundary that stops the run:
  - `canwu-resource`: a packet whose result does not fit the root's archive
    budgets, whose operation key a different request holds, that names a
    reserved key, or that does not decode or fails its settlement checks is
    skipped with `canwu.resource.ingress_skipped.v1`, changes nothing, and
    leaves its key free; room is measured on the result, so a refused
    operation needs room for its outcome only. A production output batch, or
    a completion step a plugin scheduled that can settle later as the same
    step, that does not fit while a commit or a lease release can make room
    is deferred to the plugin itself, one minute after the first deferral and
    doubling up to 1,024 minutes; work no wait can fit is skipped at once.
    A resend whose outcome is recorded settles nothing on every ingress and
    no longer rewrites the root. An expiry tick skipped for room schedules no
    successor; the next applied archive commit resumes it. An expiry tick
    whose settlement key a host completion operation holds is a resend of
    the same expiry, or is skipped with `operation_key_taken` and scheduled
    again at a boundary whose key is free, where 0.15.0 failed the boundary
    with an idempotency conflict. A tracked
    `Acquire` must be eligible at the instant it is admitted and cite current
    evidence. What still fails a resource boundary is an unreadable or forged
    archive object during a key lookup, a forged archive packet, a root that
    does not validate for a reason other than a limit, maintenance writes
    past the byte reserve, and arithmetic or encoding failure.
  - `canwu-production`: a packet that does not decode, an operation packet
    not queued by a tracked command's admission, and a completion step or
    continuation witness that production's checks refuse are refused with
    `canwu.production.ingress_refused.v1`; an acknowledgement that does not
    settle its execution exactly with `canwu.production.output_ack_refused.v1`;
    a stale or duplicate archive commit and a repeated acknowledgement settle
    as no-ops; a commit never fails for capacity. `StartExecution` refuses an
    output key under the reserved prefix, one another unsettled execution
    names, or one a resource outcome holds in the root or its archive, more
    than 64 outputs, and an output set the resource root can never hold.
  - `canwu-fiscal`: no receipt, historical-context change, action packet, or
    archive packet fails a boundary; each is refused with
    `canwu.fiscal.ingress_rejected.v1`, and every limit is a rejected outcome.
    Owed report parts are published by the next boundary at the same instant
    through the internal drain packet, or by the boundary that revives a dead
    observer, without a fiscal change. An authored state whose first
    derivation would not fit is refused when the run is created.
  - `canwu-society`: a packet that finds the queue full is a recorded
    `queue_full` ledger outcome at the boundary that admits it, not a drop.
  - `canwu-law`: each admitted law packet is applied or refused on its own
    with `canwu.law.ingress_rejected.v1`; per-boundary budgets defer work to
    a zero-delay continuation wake at the same time; a stale host
    compare-and-set, a retired culture dependency, an adoption guard that can
    never hold, and an adoption past a lifetime budget reject the proposal
    with `canwu.law.proposal_rejected.v1`; a refused archive commit records a
    `RejectedStale` terminal; a packet that names an unheld shard is refused
    before load; a signal must target a deliberating proposal; wakes no
    longer count against the ingress budget.
  - `canwu-information`: an undecodable or conflicting operation packet is
    refused with `canwu.information.ingress_rejected.v1`, the input matching
    a persisted operation is kept, operations are planned oldest first and
    one whose plan touches a record already changed in the pass waits a
    boundary, a holder the engine does not accept at publication is left
    unpublished, and a record naming a holder kind that holds no knowledge is
    refused at creation.
  - `canwu-economy-reference` and `canwu-force-supply-reference`: a second
    command reusing a settled operation ID with other input is skipped with
    an `operation_rejected` event; the economy root ends a boundary one
    revision past its record version however many packets changed it.
- **Boundary decisions no longer read retained evidence.** `canwu-law` checks
  host `expected_versions` against `current_domain_record_version`, checks
  provider citations against the bounded legal provider index it records at
  admission (at most `max_provider_packets`, lowest ingress ID forgotten
  first), and refuses a cited record version that is not replay-stable or a
  cited packet that is neither declarable now nor already declared by law.
  `canwu-information` records a delegation when its command is admitted and
  reads the `DelegatedAuthority` record afterwards, finalizes publications
  through `knowledge_heads`, and publishes each holder, kind, and subject set
  at most once per boundary. `canwu-military` cites the admitted packet that
  carries the command or tick as the operation evidence of every keyed draw,
  so reconnaissance now succeeds. `canwu-history-research` resolves related
  assessments through `replay_stable_domain_record_version`. The Ming fiscal
  validator reads only current records, replay-stable versions, and journal
  counters.
- **Sealing with work in flight.** A seal moves events, commands, and
  attempts up to the admission cursors and the other journals to their end;
  pending ingress and the unadmitted tail no longer block it. The
  continuation closure below the cut (pending ingress, the causes of pending
  work, payload-required declarations, and identity facts) is pinned in
  memory, a boundary that replaces a version whose establishing boundary is
  sealed pins the version it replaces, and every pending or declared ingress
  record keeps a provenance fact, so `plugin_ingress_matches`,
  `plugin_ingress_payload_matches`, and cancellation answer as an unsealed
  run does. The one-phase seal no longer refuses a run with
  `PayloadRequired` dependencies. A declared dependency that no longer exists
  or can no longer be read, including an ingress record first declared after
  its seal and no longer held, fails the seal, the two-phase commit, or a
  continuation checkpoint with `ArchiveNotReady` and changes nothing.
- **Seal-stable evidence identity.** Existence of sealed ordinal evidence
  comes from the journal counters and its time from a run-length index, so
  `evidence_exists` and `evidence_time` answer alike in a live, sealed,
  restored, continuation-restored, and replayed run; a knowledge origin or an
  identity-only declaration may cite evidence sealed earlier. A fresh
  operation-keyed draw accepts sealed ordinal evidence and refuses a
  non-current, non-initial record version in every run
  (`InvalidRandomOperationEvidence`; 0.15.0 accepted it unsealed). A sealed
  payload read (`command`, `event`, `ingress`, `domain_record_version` of a
  version whose existence is known) reports `EvidenceContentUnavailable`
  instead of `Ok(None)`.
- **The keyed-draw ledger.** The keyed-draw index holds every drawn address,
  retained or sealed, for the life of the run; keyed draws are no longer
  evidence dependencies, and a checkpoint, a paged checkpoint, a seal, and a
  fork do no work in proportion to them. Every restore builds the ledger
  once.
- **A command cannot schedule plugin ingress.** A command or event handler
  whose directives wrap `EnqueuePluginIngress` in `SystemDirective::Schedule`
  at any depth is refused with `InvalidPayload` before anything changes, and
  loaders refuse scheduled work holding one: the packet such a directive
  fires carries a cause but no issue time, which the full-save loader could
  not check exactly.
- **Plugins must not declare initial-scenario record versions as
  payload-required.** The engine refuses such a declaration at the seal, so a
  run whose root held one could not seal or write a continuation checkpoint
  from its first boundary on. An initial-scenario version stays readable
  after any seal, so it needs no declaration. The production and resource
  roots no longer declare one; a plugin that does cannot seal.
- **Held knowledge no longer costs a boundary.** A boundary, command, or
  scheduled batch that changes no knowledge does nothing in proportion to the
  records a run holds; a publishing boundary pays for its own records;
  `knowledge_heads` reads an index of current records and
  `knowledge_record_count_in_namespace` one count. Superseded records stay in
  the ledger, in `FullHistory` views, and in every snapshot, as before.
- **An idle boundary no longer costs the records a run holds**, and a record
  write costs the record: the current-version index is a persistent map,
  phase 7 applies its same-boundary writes once and the phase-9 commit takes
  the prepared result, records are shared rather than copied, and Patricia
  node hashes are computed once per boundary.
- **Fiscal.** The state is partitioned, so a boundary decodes and writes only
  the records its packets touch and an idle boundary reads the root only.
  Each ledger, office, jurisdiction, and observer has its own revision; an
  action is stale only when its own target changed since its issuer looked
  (a historical-context change makes nothing stale; a transition advances
  every ledger whose adoptions it changes). A re-sent action is refused at
  admission from hot state alone: its outcome is in the target's ring of 8,
  or its expected revision is at or below the target's floor. Accounting
  cycles close per scope by `CloseAccountingCycle` (a closed book takes only
  audit findings) and archive into the fiscal archive; no new book is opened
  at or below the scope's or its office's watermark, so an accounting
  partition is assessed at most once for the life of a run without reading
  the archive; no boundary reads the archive store. Observers can be
  re-pointed and removed, a government can hold a report, report lines live
  on each binding's observer record, parts are republished only when their
  64-bit digest changed, a leaving cycle publishes its parts empty, and a
  report with no hot cycle is not published. Who appoints and removes an
  institution's auditors is its scenario-declared appointment policy; an
  institution with no policy keeps only the audit bindings installed with
  the state, and `RebindAudit` is refused unless the policy makes the
  institution its own appointer. Settlement measures every record it writes
  exactly against its budget. The ledgers declare the commutation quotes and
  receipt evidence their hot books cite as payload-required; archiving a book
  ends the declaration, and `prepare_fiscal_archive` refuses a book citing a
  version newer than the sealed cut the host passes.
- **Society.** Due cohort transfers settle as a batch by default
  (`TransferSettlement::Batch`); a run that needs the 0.15.0 rule asks for
  `OneByOne`. The queue is stored as a head and one batch record per
  admitting boundary, so its evidence follows what each boundary admits.
- **Production and resource archives.** The production archive has the
  cumulative lookup index of the resource archive, commits of up to 16 blobs
  of 64 records, and receipts that leave the root, so a run may make any
  number of commits; restore validation resolves each compacted resource
  input through the resource archive's lookup index and audits that archive
  once whenever it has a head. Every hot execution and project declares the
  versions restore reads until it is archived, and a settled output's pinned
  source is no longer read back. The package archive of the two reference
  plugins has the same index, so a lookup inside a boundary reads the head
  directory, one page per level, and one blob on a hit. A host application
  that archives must keep every archive's lookup pages for the heads a
  restore, replay, or fork passes.
- **Profiling and validation.** An exact replay can be profiled boundary by
  boundary, and every profile splits the simulation core's time into named
  engine phases. The view's lookup of a record version proposed earlier in
  the boundary is a range query instead of a scan of the boundary's
  evidence.
- **Command admission no longer slows with run history.** The four admission
  checks that rescanned the retained command, attempt, and ingress journals
  (the unqueued-history check before every canonical ingress append, the
  legacy-command check, the cached-outcome lookup, and the decision
  request-in-use checks) read a derived `CommandHistoryIndex` that the
  retained journals keep in step. The retained journals are
  `RetainedJournal` values, readable anywhere as a slice but changed only
  through the runtime's push, truncate, seal, and restore methods. The index
  is never persisted, hashed, or committed, every answer equals the scan it
  replaces (debug builds assert so on every call), and no format, hash, or
  public API changes: the change is replay-neutral and seal-independent.
- **A resource boundary reads and writes what it touches.** The resource
  root persists as its live root and one record per hot terminal bucket,
  chosen by a hash of each record's identity among as many buckets as the
  candidate budget rounded up to a power of two, and a ledger in the live
  root counts the hot terminal records. Before it settles each packet the
  resource plugin attaches the outcome under every key the packet settles
  under, every hot terminal record the payload names, and the closure of
  those (a demand's hot reservations and legs, what a leg or receipt belongs
  to); every rule that counts hot terminal records reads the ledger, so a
  partial root settles every operation as the whole root would, and every
  debug build settles each boundary again on the whole root and asserts the
  same proposal. The boundary then writes the live root and only the buckets
  whose entries changed, and a boundary with nothing for the resource plugin
  reads nothing of the root. In every build a boundary that would write over
  a hot terminal record it did not attach fails with `invalid_boundary`, an
  engine invariant, instead of overwriting a stored outcome. An archive
  commit attaches the records it selects only when it applies. Other
  plugins (production, the economy and force-supply references) read the
  root through `resource_root_in_view`, `ResourceRootReader`, or
  `whole_resource_root_in_view`; the host's `resource_state` reads the whole
  root.

Known limits carried by this release, each stated in its proposal:

- A paged restore allocates what the pages describe, up to 512 MiB per
  record, even when the provider holds far fewer distinct bytes, because a
  leaf may name one chunk page many times. A host application that restores
  pages from an untrusted source authenticates the checkpoint first, for
  example by its root page ID; a restore-wide byte budget is a follow-up
  ([hostile pages](proposals/record-store-ceiling-and-cost.md#a-paged-checkpoint-holds-records-of-any-legal-size)).
- The paged-checkpoint envelope page still holds the compact checkpoint body,
  knowledge ledger and plugin components included, in one 4 MiB page; a run
  whose body exceeds it cannot prepare a paged checkpoint, and a continuation
  checkpoint is the save that works
  ([not done](proposals/record-store-ceiling-and-cost.md#not-done)).
- A boundary still takes a stable copy of the plugin components, the core
  entity set, persons, letters, and armies for phases 1 to 9, and `fork`
  still copies every journal and those maps, so a run that keeps much state
  in plugin components pays for it on every boundary
  ([not done](proposals/record-store-ceiling-and-cost.md#not-done)).
- A continuation runtime cannot produce a full snapshot, a replay journal, a
  checkpoint journal, or a paged checkpoint (`HistoryUnavailable`), holds no
  archived receipts, and its retained-evidence reads see only evidence after
  its base; a replay journal assembled from a continuation base and later
  segments is follow-up work. The keyed-draw ledger and the request index
  grow for the life of the run (about 520 bytes per tracked request and per
  drawn address). Host validators that read history or exact version bodies
  (technology, production, society, historical research, force-supply
  audits, the Ming sample cycle) have no continuation form and stay
  seal-dependent, as does any undeclared non-current record version
  ([non-goals](proposals/continuation-checkpoint.md#non-goals),
  [what a restored run can and cannot do](proposals/continuation-checkpoint.md#what-a-restored-run-can-and-cannot-do)).
- What a continuation restore verifies without history is the state and its
  commitments; the carried evidence records, the pending set, the keyed
  entries' evidence, and the settled cut are covered only by the
  `continuation_hash` the host stored, so a host restores with
  `from_continuation_checkpoint_verified` and never gives the checkpoint to
  player, agent, or remote clients
  ([identity and trust](proposals/continuation-checkpoint.md#identity-and-trust)).
- R4 (a dependency is added only while its evidence is still readable) stays
  a plugin obligation; the engine enforces it only by pinning at commit, and
  a violation is `ArchiveNotReady` at the next seal
  ([the rule plugins obey](proposals/continuation-checkpoint.md#the-rule-plugins-obey)).
- Superseded knowledge records stay in every holder's ledger and every save
  for the life of the run; the host and viewer knowledge queries and
  `audit_knowledge_record` still cost the holder's whole ledger per call
  ([what each operation costs now](proposals/knowledge-ledger-cost-and-authentication.md#what-each-operation-costs-now)).
- Plugin-scheduled resource work waiting on an archive backlog or on reserved
  room is retried, at most about once a day once its delay has stopped
  growing, until the host application commits or releases, and the run cannot
  seal while a deferral waits; an activated lease never expires; a
  `Requested` acquisition holds its reservation until it is granted or
  aborted; a production output batch skipped for room, for a taken key, or
  for an output account that changed revision leaves its execution
  `CompletedPendingOutputSettlement`
  ([open decisions](proposals/resource-refusals-without-stalls.md#open-decisions)).
- Production: a re-sent production operation whose outcome was archived is
  applied again; a well-formed plugin-scheduled packet that is forged, a
  failed store read, counter overflow, and the root's 256 MiB byte cap still
  fail a production boundary; any admitted production packet, a refused one
  included, triggers the incident and report systems; preparing, enqueueing,
  and settling an archive commit cost the selected records times the hot
  outcomes, so a host commits small batches often
  ([open decisions and follow-up](proposals/production-archive-volume.md#open-decisions-and-follow-up)).
- The reference package archive keeps every maintenance receipt in its root,
  so a run makes at most `MAX_PACKAGE_ARCHIVE_MAINTENANCE_RECEIPTS` (8,192)
  archive commits per reference plugin, after which the enqueue helpers
  refuse; the economy root then fills to its 8,192 hot operation outcomes
  (the default `max_operation_outcomes`; the type cap is 32,768)
  and the run stops there. Its superseded lookup pages are reclaimed only
  from each batch's list
  ([known limits](proposals/reference-archive-and-replay-profile.md#known-limits)).
- Law: `max_provider_packets` bounds how long after admission a provider
  packet can be cited; `DelegatedAuthority` records are never retired and
  grow with the delegation commands a run admits; a pile-up of `D` dirty
  procedures under budget `B` makes about `D^2 / B` provenance reads over
  its continuation chain
  ([open decisions](proposals/law-information-military-correctness.md#open-decisions)).
- Fiscal: observers are scope-granularity and `OnChange` only, so a world
  with thousands of observers whose institutions change daily drains for
  many same-instant boundaries (4,000 observers whose institutions all
  change need 63 boundaries at one instant; institution granularity,
  `Interval` cadence, and domain-entity holders are phase 3); an action ID
  reused for a different decision is detected only while the earlier outcome
  is in the ring; external-operation uniqueness is checked within a scope's
  hot books; the host archive helpers assemble the whole committed state
  (about 1 s at 68,000 records); a receipt or context change refused for the
  byte budget leaves no record in the state; a stale commit refused for lack
  of head room has no state handle and the host abandons its store copy
  ([what remains](proposals/world-scale-fiscal.md#phase-2-as-implemented),
  [open decisions](proposals/fiscal-and-society-limits.md#open-decisions)).
- Restoring a large unsealed run is slow: after the fiscal burst its
  snapshot is 1.09 GB, almost all retained evidence and published knowledge,
  and restoring it takes 231 s; sealing and the continuation checkpoint are
  the answer
  ([what remains](proposals/world-scale-fiscal.md#phase-2-as-implemented)).
- The engine's share of admitting a command no longer grows with history,
  but about half of what is left, about 0.15 ms per command in a
  50,000-scope world, is the per-command transaction checkpoint, which
  clones the people, letter, army, plugin component, and scheduled action
  maps so that a failed command can be rolled back; it grows with the
  world's size. Persistent maps for those collections, or a capture of only
  what a command can change, are a follow-up
  ([the per-command transaction checkpoint](proposals/command-admission-history-index.md#follow-up-the-per-command-transaction-checkpoint)).
- The Ming fiscal validator no longer checks that a superseded quote or
  record-version audit citation names the exact change index of its
  establishing boundary; a forged change index within the version's limits is
  accepted alike in every mode
  ([invariants](proposals/reference-archive-and-replay-profile.md#seal-stable-reference-validation)).
- Society: a boundary that refuses a packet for a full queue rewrites the
  cohort exchange ledger, which keeps every outcome for the life of the run
  ([open decisions](proposals/fiscal-and-society-limits.md#open-decisions)).
- Resource: the boundary that applies an archive commit rewrites one bucket
  per archived record, about 25 µs, 210 allocations, and 1.3 KB of journal
  each (103 ms at 4,054 records, 524 ms at 16,054), so a host with a large
  backlog commits it in batches and acknowledges each before it prepares the
  next; a 64-page commit that goes stale records a retention handle of about
  13 KB in the live root, so a root near its byte cap has room for about five
  unacknowledged stale commits of that size; the live root (accounts, open
  demands, active transfers, leases, report grants, observation heads) is
  still decoded, validated, and re-encoded whole once per operation
  boundary, and finished leases stay in it until their last receipt is
  archived; `resource_state`, archive preparation, restore validation, and
  the force-supply reference's settlement and acknowledgement of a resource
  outcome still read the whole root
  ([known limits](proposals/resource-root-write-cost.md#known-limits)).
- `Send` runtime: a provider or store a run holds must be `Send + Sync`, and
  the handles promise `Send` only, so a host that wraps one run as another
  run's provider relies on the handles being `Sync` today, which a later
  release may withdraw; a provider that blocks on a lock a host thread holds
  delays the boundary that loads from it, and a poisoned lock in a host store
  is the host's to recover; while a fork is live on a worker the host keeps
  the lookup pages and package archive objects that fork still reads
  ([host guidance](proposals/send-runtime.md#host-guidance)).

Headline measurements, each from its proposal and, where one exists, from the
reports under `benchmarks/baselines/` (release builds, one Windows x86-64 machine shared
with other builds; allocation counts are exact, elapsed times show the order
of magnitude):

| Measure | Workload | 0.15.0 | 0.16.0 |
| --- | --- | ---: | ---: |
| Idle boundary with knowledge held | 65,536 held report records, no system due (`knowledge-ledger-profile`) | 182 ms, 1,459,736 allocations | 0.026 ms, 215 allocations |
| Idle boundary with records held | 65,536 domain records, nothing written (`record-write-profile`) | 51 to 67 ms, 404,364 allocations | 0.08 to 0.10 ms, 184 allocations |
| One record write | 2.45 KiB structured record into a store of 65,536, 10,000 writes per boundary | 526 µs, 2,048 allocations | 24.3 µs, 91 allocations |
| Paged checkpoint of a large record | one 1.2 MB and one 32 MB record (`paged-record-profile`) | refused | 33.4 ms to prepare, 472 ms to restore |
| 64 `knowledge_heads` calls | 65,536 held records | 832 ms | 0.190 ms |
| Checkpoint, paged checkpoint, seal, fork of a sealed compact run | 100,000 sealed keyed draws (`keyed-draw-profile`) | 4,730,434 allocations for `checkpoint()`, paged checkpoint refused | 185 allocations; 248; 1,112; 291 |
| Continuation checkpoint against full save | month 14 of `continuation-profile`, 10 keyed draws per packet | full save 159.1 MB, written in 436 ms, restored in 6,244 ms | 5.72 MB, 38.8 ms, 207 ms |
| World-scale fiscal, spread day | 137 assessments over 50,000 scopes, 4,200 institutions, 4,000 observers (`fiscal-world-profile`, `world`) | not reachable (caps) | 56 ms admission, 82 ms settlement, 3 drain boundaries |
| World-scale fiscal, burst | 50,000 assessments in one boundary | not reachable | 2,139 ms admission, 4,790 ms settlement, 62 drain boundaries (about 11.5 s at the instant) |
| Fiscal settling boundary of 40 actions | 48 institutions, four observers (`fiscal-profile`, allocations) | 6,476,053 | 231,492 |
| Production archive commit chain | 30,000 one-record commits through the plugin (`production-archive-profile`) | stops at 8,192 commits, root 3.37 MB | root 4.8 KB, 1.0 ms per boundary, miss lookup 46 µs |
| Production restore of one compacted input | resource archive of 100,010 records in 3,705 commits | 2.09 s, 37,050 objects | 123 µs, 14 objects |
| Package archive lookup, miss | 102,400 archived records in 200 commits | 488 ms, 1,000 objects | 32 µs, 5 objects |
| Law refusal | 500 duplicate submissions in one boundary among 1,000 open proposals (debug build) | 181 s with a reload per refusal (first fix) | 0.42 to 0.48 s |
| Profiled boundary | 4,000 daily boundaries, four boundary systems | not profiled in replay | 27.0 µs profiled against 25.5 µs unprofiled |
| Command admission after a long run | 4,200 fiscal batch commands admitted after a 50,000-scope burst (`fiscal-world-profile`, `world`), engine share per command | 0.71 ms (0.40 ms in a fresh world) | 0.31 to 0.34 ms (0.29 to 0.31 ms fresh); the host's enqueue of the 4,200 commands 1.6 to 1.8 s → 0.41 to 0.46 s |
| Resource operation boundary over a backlog | one refused allocation pass with 4,000 hot terminal records (`resource-root-profile`) | 397 ms, 4.43 MB of journal, 2,388,771 allocations (64.6 ms and 694,822 with the record store package alone) | 0.24 ms, 8.1 KB, 1,070, the same as with no backlog; 0.42 ms and 10.7 KB at 16,000 |
| Idle boundary beside a resource backlog | another plugin's packet only, 4,000 hot terminal records | 29.1 ms, 198,154 allocations (15.3 ms with the record store package) | 0.037 ms, 294 allocations |
| Resource archive commit | every hot record, 4,054 and 16,054 records committed | 102 ms, 2.24 MB (4,054) | 103 ms, 5.21 MB, 849,342 allocations (4,054); 524 ms, 20.8 MB (16,054): about 25 µs and 1.3 KB per archived record, paid once |
| `Send` runtime | `keyed-draw-profile`, live boundary on a fork and `compact_fork` at 10,000 retained draws, before and after the `Arc` provider | 104.4 µs; 13.1 µs | 103.5 µs; 9.3 µs: the same allocations and bytes in every case, every elapsed difference inside one build's run-to-run spread |

Snapshot format 8 and the hash algorithms are unchanged. The engine version in
every checkpoint hash changes, first-party plugins that take their plugin
version from the crate version report a new one, and the exact
engine-version check rejects 0.15.0 saves; retain the 0.15.0 engine to read
them.

Version 0.15.0 is a pre-1.0 minor release. Each group of changes has a
proposal that gives its design, invariants, and measurements:

- [society settlement cadence and runtime revision](proposals/society-cadence-and-runtime-revision.md)
  (downstream gaps G-40 and G-45);
- [same-instant supersession and unplaced persons](proposals/same-instant-supersession-and-unplaced-persons.md)
  (G-58 and G-49);
- [keyed-draw index, draw ID, and boundary profile](proposals/keyed-draw-index-and-settlement-profile.md)
  (G-50, G-51, and G-47);
- [resource archive lookup and volume](proposals/resource-archive-lookup-and-volume.md)
  (G-52 and G-54);
- [single-step completion lease and runtime protected-floor install](proposals/resource-single-step-lease-and-floor-install.md)
  (G-53 and G-56);
- [fiscal throughput and authority](proposals/fiscal-throughput-and-authority.md)
  (G-41, G-44, G-48, and G-57, and fiscal reports).

New and changed public contracts, by crate:

- `canwu-sim`, re-exported by `canwu-api`:
  - `SimulationView::knowledge_heads(holder, kind, subjects)` returns
    `KnowledgeHeads { records, truncated }`: the global IDs of a holder's
    current records of one schema kind (those no record of the holder
    supersedes) that carry every listed subject. A publishing system uses it
    to name the records its next record supersedes. It needs the
    `canwu.core.knowledge` read, returns at most 64 IDs (the newest when more
    match, with `truncated` set, which is not an error), and reads committed
    state and the boundary being settled, so live, sealed, restored, and
    replayed runs return the same IDs. Additive.
  - `PersonDraft::placement: Option<PersonPlacement>` replaces
    `PersonDraft::government` and `PersonDraft::current_location`, so a draft
    is placed or it is not. A draft without a placement creates an unplaced
    person: an identity in the entity registry with person availability and a
    created-person receipt, and no `Person` record in the `WorldSnapshot`
    projection. The creation evidence `BoundaryPersonCreation::person` is the
    new flat `BoundaryCreatedPerson`, with `placement()`, `is_placed()`, and
    `person_record()`. Both changes are source-incompatible.
  - `SimulationView::random_draw_for_operation` takes the arguments of
    `random_sample_for_operation` and returns
    `RandomOperationDraw { draw_id, sample }`: the sample with the
    `RandomDrawId` of its draw evidence, so a record can cite the draw it was
    computed from. `RandomSample`, `random_sample_for_operation`, and
    `random_range_for_operation` are unchanged. Additive.
  - An opt-in wall-time profile of settled boundaries:
    `set_boundary_profiling`, `boundary_profiling`, and
    `take_boundary_profiles` on `Canwu`, `CompactedCanwu`, `Simulation`, and
    `CompactedSimulation`, with `BoundaryProfileBatch { profiles, dropped }`,
    `BoundaryProfile { boundary_id, settled_at, total_micros, handlers }`,
    `BoundaryHandlerTiming { kind, phase, plugin, name, elapsed_micros }`,
    `BoundaryHandlerKind` (`BoundarySystem`, `CommandHandler`, `EventSystem`),
    and `MAX_RETAINED_BOUNDARY_PROFILES` (1,024). Profiling is off in a new,
    restored, replayed, and forked runtime. It is a host diagnostic outside
    authoritative state: a profiled run produces the same receipts, evidence,
    hashes, snapshots, and replay journal. Additive.
- `canwu-society`:
  - `SocietyPlugin::with_settlement_cadence(cadence)` runs the society's four
    settlement systems on a host-chosen `SystemCadence` category;
    `SocietyPlugin::DAILY` and `SocietyPlugin::default()` keep `Daily`, and
    `EventDriven` is refused at registration. A transition rate applies once
    per settlement, whatever the cadence. The cadence is recorded in the
    persisted plugin descriptor, so a run is restored and replayed only with
    a plugin of the same cadence (`PluginManifestMismatch` otherwise);
    `from_society_snapshot_json_with_plugin` restores a run on another
    cadence. `SocietyPlugin` is now a struct with a private field, `Clone`
    but not `Copy`, which is source-incompatible: code that wrote
    `SocietyPlugin` as a value writes `SocietyPlugin::DAILY`.
  - On a cadence coarser than `Daily`, everything the society's phase-7
    system writes waits for a settlement: due transfers, rebases, lifecycle
    deltas, pressure revisions, institutional decisions, and transitions.
    Of the due transfers that share a cohort, one completes per settlement
    and the others settle as `stale_source`, as transfers due on one day
    of a `Daily` society already do. The owner-side queue record is
    rewritten whole by every boundary that admits a packet, so the
    evidence of a queue that waits a period grows with the square of its
    packets, and a packet that arrives while `MAX_SOCIETY_INGRESS_QUEUE`
    (4,096) wait is dropped with only a rejection event.
  - The `revise_society_pressure` command (`PressureRevisionDecision`, built
    into a ticket by `pressure_revision_ticket`) lets the institution behind
    an alignment revise, within the alignment's affected cohorts, policy
    pressure rows it issued and the activity and reach of its target's
    influence edges and organization nodes; an organization row needs an
    alignment that covers every cohort. A decision revises at most
    `MAX_PRESSURE_REVISION_ROWS` (256) rows, applies as a whole or not at
    all, and takes effect at the first society settlement after the boundary
    that admits its internal `society_pressure_revision_v1` packet.
    `SocietyCohortExchangeLedger::pressure_revisions`, a new public field
    that is omitted while empty, keeps the latest applied and the latest
    rejected decision of each alignment. The new field is
    source-incompatible for struct literals.
  - Also new: `SocietyPlugin::settlement_cadence`,
    `PolicyPressureRevision`, `InfluenceEdgeRevision`,
    `OrganizationRevision`, `PressureRevisionChoice`,
    `PressureRevisionOutcome`, `PressureRevisionOutcomes`,
    `SocietyPressureRevisionV1`, the events `society_pressure_revised_v1`
    and `society_pressure_revision_rejected_v1`, and constants for the
    command, ingress, event, and rejection-reason names.
- `canwu-resource`:
  - Each archive commit directory commits to a cumulative lookup index
    through the new required field
    `ResourceArchiveIndexDirectoryV1::lookup_root`: a content-addressed
    16-way trie over key digests, made of `ResourceArchiveLookupPageV1`
    objects of at most 4 KiB in the namespace
    `canwu.resource.archive.lookup-page`.
    `archived_resource_terminal_record` and
    `archived_resource_operation_outcome` read the head directory and one
    lookup page per index level, plus one blob on a hit, instead of walking
    and authenticating every commit. The cost of a cold lookup therefore
    follows the logarithm of the archived records and does not depend on the
    number of commits, and a lookup no longer returns
    `ResourceError::LimitExceeded`. The 2,048-commit limit
    `MAX_RESOURCE_ARCHIVE_LOOKUP_DIRECTORIES` is removed, so a run may make
    any number of archive commits. A missing or malformed archive object is
    an error, never a miss.
  - `ResourceState::prepare_resource_archive(candidate_limit, store)` takes
    the archive store, which it reads to extend the index; `()` implements
    `ResourceArchiveStore` for a root that has no archive head yet.
    `PreparedResourceArchiveBatchV1` gains `additional_pages`,
    `lookup_pages`, and `superseded_lookup_pages`. All of these are
    source-incompatible.
  - One commit carries up to `MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS` (4,096)
    records as up to `MAX_RESOURCE_ARCHIVE_COMMIT_PAGES` (16) blobs of 256.
    `max_archive_candidates` may be set up to
    `ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES` (4,096); the canonical value
    stays 256. `ResourceLimitsV1::validate` now requires
    `max_archive_maintenance_receipts` to be at least
    `max_archive_candidates`, and its hard maximum rises from 1,024 to 4,096.
    One rule is unchanged and matters when sizing the budget: an operation
    that does not fit the candidate budget fails its boundary and stays
    queued until an archive commit makes room; it is not a recorded
    rejection. The budget must cover the backlog plus every terminal
    record the operations due at one boundary can produce. Every boundary
    that changes the resource root also costs time and journal bytes in
    proportion to the hot terminal records: in the proposal's
    measurements, about 50 to 95 microseconds and 1.1 KB of journal for
    each hot record.
  - Also new: `ResourceArchiveLookupEntryV1`,
    `PreparedResourceArchiveLookupV1`, `PreparedResourceArchivePageV1`,
    `prepare_resource_archive_lookup`, `resource_archive_lookup_key_digest`,
    `live_resource_archive_lookup_pages`, and the lookup constants
    `MAX_RESOURCE_ARCHIVE_LOOKUP_LEAF_ENTRIES`,
    `MAX_RESOURCE_ARCHIVE_LOOKUP_DEPTH`, and
    `MAX_RESOURCE_ARCHIVE_LOOKUP_PAGE_BYTES`.
  - `ResourceCompletionOperationV1::SingleStepLease(SingleStepCompletionLeaseV1)`
    takes a completion lease whose only participant is the resource plugin
    from nothing to active in one operation. "Only participant" means that
    the lease's `expected_participants` is exactly `{"canwu-resource"}`. The
    operation runs the acquire, grant, prepare, and activate steps with the
    checks each has on its own, and its activation certificate equals the one
    the four steps produce for the same acquisition, grant, and targets at
    the same boundary, so the operation it authorizes cannot tell the paths
    apart. It leaves one `CompletionLease` outcome, keyed
    `resource:completion:lease:{acquisition}`, and one receipt, where the
    four steps leave four of each: in the committed fixture a lease with its
    completion receipt goes from 9 terminal records and 4 archive lookups to
    3 and 1, and a same-place transfer from 27 and 15 to 15 and 9. A tracked
    command cannot carry it; it enters through
    `enqueue_resource_completion_operation` or a plugin that declares the
    completion ingress. A domain refusal is the operation's recorded
    rejection and leaves no part of a lease behind. The four-step path stays
    for a lease with any other participant. The new variant is
    source-incompatible for exhaustive matches.
  - `ResourceProtectedFloorRequestV1::install` lets an account's custodian
    set a floor of any quantity at runtime: `SetProtectedFloor` carries a
    content-addressed revision
    (`ProtectedFloorPolicyRevision::content_addressed`) and installs it and
    points the account at it together or not at all. A content-addressed
    revision is always named with its body. A root holds at most
    `MAX_PROTECTED_FLOOR_POLICY_REVISIONS` (4,096) revisions, authored and
    content-addressed together, as one quota shared by every custodian;
    `ResourceState::install_protected_floor_policy` and
    `ResourceState::validate` enforce it, and a runtime install at the bound
    is a recorded `limit_exceeded` rejection. Every applied
    `SetProtectedFloor` retires the content-addressed revisions that no
    account and no demand in the root refers to, whoever installed them; an
    authored revision is never retired. The new field is source-incompatible
    for struct literals, which add `install: None`, and it is omitted from
    the canonical encoding while `None`.
  - Also new: `RESOURCE_COMPLETION_OPERATION_KEY_PREFIX`,
    `PROTECTED_FLOOR_POLICY_CONTENT_ID_PREFIX`,
    `MAX_PROTECTED_FLOOR_OVERRIDE_CLASSES`,
    `ProtectedFloorPolicyRevision::is_content_addressed`,
    `ResourceCompletionOperationV1::has_canonical_operation_key`, and
    `ResourceOperationRequestV1::request_digest`.
- `canwu-fiscal`:
  - Several fiscal actions settle in one boundary, in admission order. Each
    is compared with the procedure revision the state had when the boundary
    began and is validated against the state the previous action left. One
    boundary applies at most `MAX_FISCAL_ACTIONS_PER_BOUNDARY` (64) actions;
    only an action that is current and authorized counts, and a further one
    is `Rejected` with `FISCAL_BOUNDARY_ACTION_LIMIT`. Admission bounds a
    request (`MAX_FISCAL_ACTION_JSON_BYTES`, 32 KiB), its free text
    (`MAX_FISCAL_ACTION_TEXT_BYTES`, 2,048 bytes), and its units and
    referenced IDs (`MAX_FISCAL_IDENTIFIER_BYTES`, 160 bytes). An action
    whose result would not fit the state byte budget, less a 16 KiB reserve,
    is rejected as its own outcome with `FISCAL_STATE_BUDGET_EXHAUSTED`.
  - `FiscalAction::RebindAuthority` replaces a binding's authorized actor,
    acting actor, and authority basis in one commit. It is issued under the
    binding it replaces, by its authorized actor or by the institution
    deciding as a body (a decision whose origin is the institution with no
    responsible actor), never by an acting actor or a third person. Every
    person it names must exist, and a new basis must be the current version
    of its record at admission and in the state the settling boundary began
    with. The binding records the action and its issuer in the new public
    field `FiscalAuthorityBinding::rebound_by` (`FiscalRebinding`).
  - `FiscalAuditBinding`, held in the new `FiscalState::audit_bindings`,
    admits an auditor from outside an institution for `RecordAudit` on that
    institution's scopes and for nothing else, while its own authority basis
    is current. `FiscalAction::RebindAudit` installs, replaces, or removes
    one, under the rules of an authority rebind. Every finding settled from
    0.15.0 names who entered it in the new public field
    `FiscalAuditFinding::entered_by` (`FiscalActionIssuer`,
    `FiscalIssuerRole`). The audited institution installs and removes its
    own auditors, so an audit binding establishes who entered a finding, not
    that the auditor is independent.
  - An observer's fiscal report is one summary record and parts of
    `FISCAL_REPORT_FACTS_PER_PART` (16) facts: `FiscalReportRecord`, version
    2 of the `fiscal_report` knowledge schema. Aggregate IDs are stable, a
    boundary republishes only the parts whose facts changed, and each record
    supersedes the current record of its own line, which the report system
    finds with `SimulationView::knowledge_heads`. A reader calls
    `fiscal_reports(&viewer)` or `assemble_fiscal_reports` and gets one
    `FiscalReport` for each observer binding. One boundary publishes at most
    `MAX_FISCAL_REPORT_RECORDS_PER_BOUNDARY` (1,024) report records; the
    parts that are left are named in `pending_parts` and published by the
    next boundary that changes the fiscal state.
    `FiscalState::report_plan` (`FiscalReportPlan`) is a new public field.
  - The two new `FiscalAction` variants are source-incompatible for
    exhaustive matches, and the new public fields on
    `FiscalAuthorityBinding`, `FiscalAuditFinding`, and `FiscalState` for
    struct literals. Also new: `FiscalReport`, `FiscalReportSummary`,
    `FiscalReportPart`, `MAX_FISCAL_REPORT_PARTS`, and the stable reasons
    `FISCAL_AUTHORITY_BASIS_NOT_CURRENT` and `FISCAL_ISSUER_NOT_BOUND`.

The source-incompatible changes are the `PersonDraft` and
`BoundaryPersonCreation` shapes; the `SocietyPlugin` type; the new variants
of `ResourceCompletionOperationV1` and `FiscalAction`; the new public fields
on `SocietyCohortExchangeLedger`, `ResourceArchiveIndexDirectoryV1`,
`PreparedResourceArchiveBatchV1`, `ResourceProtectedFloorRequestV1`,
`FiscalAuthorityBinding`, `FiscalAuditFinding`, and `FiscalState`; the
`prepare_resource_archive` signature; and the removed constant. The release
is therefore a minor version.
`PersonDraft` also rejects unknown fields when decoded: a draft written as
JSON in the 0.14.0 shape fails to decode instead of becoming unplaced. That
protection does not reach a draft an application flattened into its own
struct with `#[serde(flatten)]`, where the old shape decodes as unplaced, so
an application must not flatten a `PersonDraft`.

Version 0.15.0 also changes these behaviors, which are visible to existing
code and runs:

- Settlement and snapshot validation now apply one rule to the records a
  published knowledge record may supersede or contradict. A target must be a
  record of the same holder and schema kind that an earlier boundary
  committed, whatever its learned time, or that the same boundary published
  with `SameBoundary` visibility in an earlier phase. Under 0.14.0 snapshot
  validation compared learned times instead. It refused a target learned at
  the same instant in an earlier boundary, which settlement admits, so a
  plugin that superseded a holder's record in two boundaries of one instant
  wrote a save that no load accepted. It also accepted a phase-4 record
  naming an earlier phase-4 record of its own boundary, which settlement
  refuses. What settlement admits is unchanged.
- An operation-keyed request for an address the run has already drawn no
  longer depends on evidence retention. It returns the recorded draw when
  the evidence reference, bound, and purpose match, and
  `RandomOperationConflict` when they do not; 0.14.0 returned
  `InvalidRandomOperationEvidence` once a seal had removed the evidence, so a
  sealed run refused an exact retry that its unsealed replay answered. In a
  view with a random session, an undeclared stream or a malformed address is
  now reported before the evidence is looked at. A fresh draw still needs
  operation evidence that exists at the reader's cut.
- The runtime keeps its index of operation-keyed draws as derived state,
  extended when a boundary commits and rebuilt on restore, instead of
  rebuilding it at every boundary and copying it for each due system. A
  boundary no longer does work in proportion to the keyed draws the run has
  kept. A checkpoint, a paged checkpoint, a seal, a fork, and a restore
  still cost time per keyed draw ever made, and the index keeps one entry in
  memory for each drawn address for as long as the run lives (522 bytes each
  in the proposal's measurement).
- A society settlement writes the society root only when it changes more
  than a timestamp. `last_transition_at` is the time of the last settlement
  that changed a distribution or a carried remainder. `last_mobilization_at`,
  `last_aggregation_at`, and `last_projection_at` are the times those views
  were last materialized, and a set timestamp means the view matches the
  authoritative state. A projection's `observed_at` is the time that
  observer's own estimate last changed; it is recorded history that
  validation only bounds from above. A host that read these fields as the
  time of the latest settlement uses the time of the latest boundary that
  carried the cadence. `settle_transitions` returns `false` and leaves the
  state untouched when it changes nothing. An idle society no longer emits
  record-change events, so it no longer wakes other plugins' event-driven
  systems at the next boundary.
- A refused society command is a recorded rejection, and the run continues.
  `set_institutional_policy` refuses bad fields as `InvalidPayload`, an
  unknown alignment or a missing society root as `InvalidAuthority`, and a
  version that is not newer than the applied or pending one, including a
  resend, as `IdempotencyConflict`. `transfer_cohort_population` refuses the
  same cohort as source and destination as `InvalidPayload`, a missing
  society root as `InvalidAuthority`, an unknown cohort as `EntityNotFound`,
  the operation ID of a pending transfer with other data as
  `IdempotencyConflict`, a due time in the past as `InvalidDuration`, and a
  stale expected source version as `ValueOutOfRange`. A defective
  cohort-transfer packet is skipped with a `society_ingress_rejected_v1`
  event (`malformed_payload`, `unauthorized_origin`, `authority_unavailable`,
  `unknown_cohort`, or `operation_id_conflict`), and its boundary commits.
  Under 0.14.0 each of these failed the boundary and every later canonical
  step. A host that matched the old codes, or that detected a refusal by a
  failed boundary, reads the rejected command attempt or the event instead.
- An archive commit in `canwu-resource` no longer fails its boundary for
  capacity. The maintenance receipt of a stale commit is not an archive
  candidate: it stays in the root, outside the budgets, until its retention
  is acknowledged, and is then removed. Under 0.14.0 a stale commit against
  a full candidate budget failed every later boundary. A retention
  acknowledgement that arrives twice, or after a later commit archived the
  receipt it names, settles instead of failing its boundary. Within one
  boundary the resource plugin now settles archive commits and retention
  acknowledgements before its other packets, so a commit prepared from the
  root the boundary started from applies even when an operation was admitted
  ahead of it.
- A host application that archives resource records must now keep the
  archive's lookup pages: a restore, an exact replay, or a fork reads the
  lookup index of each archive head it passes. The engine never deletes one.
  `superseded_lookup_pages` names the pages a host application may delete if
  it gives up restoring, replaying, and forking from points before a commit:
  only after that commit settled as `Applied`, and only once a durable
  snapshot or checkpoint taken after it exists.
  `live_resource_archive_lookup_pages` recomputes the pages a live run reads.
- A tracked resource command that reuses an operation key for a different
  request no longer fails a boundary. When the key's outcome is in the root
  or the archive, the command is refused at admission with
  `IdempotencyConflict`; when it was admitted before the first request
  settled, its packet settles nothing and the outcome under the key names
  the request that owns it. Under 0.14.0 the boundary that settled a reused
  key still in the root failed, and so did every later one.
- An operation key under `resource:completion:` is reserved for completion
  operations. Any other request that names one is refused: at admission for
  a tracked command, by `resource_adapter_ingress` and
  `enqueue_resource_allocation`, and as an error from
  `ResourceState::apply_operation`. A holder can still take a completion key
  with the two completion operations it may send as tracked commands: an
  `Acquire`, and an `Abort` of a lease it holds.
- A packet on the completion ingress whose operation key a different request
  holds settles nothing, and its boundary commits. Under 0.14.0 that boundary
  failed, and so did every later one.
- A tracked `Abort` is authorized by the holder of the acquisition in the
  root, not by the holder the request names. An abort by another holder, or
  for an acquisition the root does not hold, is rejected at admission with
  `InvalidAuthority` and leaves nothing under the abort key.
- A single-step lease whose later `Release` key would not be a valid
  operation key is refused with `invalid_identifier`.
- An `Acquire` that names an acquisition the root already holds is a recorded
  `idempotency_conflict` rejection. A completion operation whose identities
  are too long to form its operation key is refused at admission or by
  `enqueue_resource_completion_operation`, and one that reaches settlement
  is a recorded `invalid_identifier` rejection instead of a panic.
- A scenario that installs more than 4,096 protected-floor policy revisions
  is refused, and so is a scenario revision whose identity lies under
  `resource:protected-floor:` without being derived from its content.
- Fiscal actions admitted to one boundary now settle instead of all but the
  first being rejected as stale. A later action of the same boundary is
  stale only when it would overwrite an adoption, authority binding, or
  audit binding that an earlier action of that boundary created or changed.
  An execution receipt or a historical-context change that settles in the
  same boundary no longer makes an action stale; one that settles in the
  boundary that admits the action's command still does.
- A fiscal action never fails a boundary for the others. An oversized
  request, over-long text or references, and a non-canonical ID of a new
  entry are rejected at admission as `InvalidPayload`, and so is a rebind
  that names a person who does not exist, as `EntityNotFound`. An action
  that settlement can give no outcome is dropped: it changes nothing, its
  action ID is not consumed, and one `canwu.fiscal.action_dropped.v1` event
  names it and the institution it was issued for. An accepted command whose
  action has no outcome after the next boundary was dropped. Under 0.14.0
  such a boundary failed on every retry.
- Settlement re-checks the role an issuer held at admission against the
  state the action settles on. An action of an authorized actor or auditor
  who has since been replaced is rejected with `FISCAL_ISSUER_NOT_BOUND`,
  and the basis a rebind or an audit binding relies on must still be current
  (`FISCAL_AUTHORITY_BASIS_NOT_CURRENT`). Authority bases are read from the
  current-version provenance index at admission and at settlement, which a
  seal cannot change.
- An invalid fiscal catalog or state is refused when the run is created or
  restored, because plugin activation now validates both. Under 0.14.0 it
  was accepted and failed the first boundary that admitted anything. A state
  is also refused when an observer binding names a person who does not
  exist (the state record now references each observer's person under the
  role `observer`, so encode it with `FiscalState::into_record`), when an
  assessment's unit or accounting cycle, or the namespace, name, and ID of a
  scope's domain-record institution together, exceeds 160 bytes, and when
  the scenario's knowledge carries a `fiscal_report` record of schema
  version 1. A binding may now cite a record of an external evidence kind as
  its authority basis.
- The four fiscal boundary systems return before they decode the fiscal
  records on a boundary that has nothing for them; a state still at its
  initial-scenario version is derived as before. Activation does not
  recompute derived fields, so a restored state whose transition candidates
  or aggregates were altered outside the engine keeps them until its next
  fiscal write.
- A reader that decoded one `fiscal_report` record as a `FiscalProjection`
  calls `fiscal_reports` instead. A boundary that changes nothing an
  observer can see publishes nothing to that observer, so a report's `as_of`
  is the time it last changed. A holder with several observer bindings gets
  one report for each. A report larger than one knowledge record is
  published instead of failing its boundary, which under 0.14.0 happened
  past about 196 aggregates. A sealed run supersedes the reports it
  published before the seal. Nothing is published to an observer whose actor
  is dead: the changed parts are deferred and go out with the first fiscal
  change after the person is alive again. A report plan that comes with a
  scenario is ignored.

Known limits carried by this release, each stated in its proposal:

- An operation that does not fit the resource archive-candidate budget
  fails its boundary and stays queued until an archive commit makes room,
  and a commit can free at most the budget minus one
  ([choosing the budget](proposals/resource-archive-lookup-and-volume.md#choosing-the-budget)).
- Every boundary that changes the resource root still decodes, validates,
  and journals all of its hot terminal records
  ([choosing the budget](proposals/resource-archive-lookup-and-volume.md#choosing-the-budget)).
- The restore audit of the resource archive is linear in the archive, the
  production archive still has a lifetime limit of 8,192 commits, and the
  force-supply reference archive still walks its commit chain
  ([measurements](proposals/resource-archive-lookup-and-volume.md#measurements),
  [other archives](proposals/resource-archive-lookup-and-volume.md#other-archives)).
- A single-step lease that finds no room in the archive-candidate or hot
  outcome budget, a failed archive lookup, or the state byte cap still fails
  the boundary that settles it, so a host application checks headroom first
  ([single-step completion lease](proposals/resource-single-step-lease-and-floor-install.md#single-step-completion-lease-downstream-gap-g-53)).
- An active completion lease never expires, and a stray `Requested`
  acquisition blocks every single step that sorts after it
  ([what a host application has to watch](proposals/resource-single-step-lease-and-floor-install.md#what-a-host-application-has-to-watch)).
- The 4,096 protected-floor revisions are one quota shared by every
  custodian, below the canonical account limit, and an archived demand keeps
  only the identity of the floor it was admitted under
  ([runtime protected-floor install](proposals/resource-single-step-lease-and-floor-install.md#runtime-protected-floor-install-downstream-gap-g-56)).
- A first operation-keyed draw that cites evidence a seal archived is
  refused where an unsealed run would draw
  ([an exact retry after a seal](proposals/keyed-draw-index-and-settlement-profile.md#an-exact-retry-after-a-seal)).
- A checkpoint, a paged checkpoint, a seal, a fork, and a restore still do
  work for every keyed draw the run has made, and the keyed-draw index keeps
  one entry in memory for each drawn address
  ([what it costs, and what still grows](proposals/keyed-draw-index-and-settlement-profile.md#what-it-costs-and-what-still-grows)).
- Under a coarse society cadence one due transfer per cohort completes per
  settlement, and the owner-side queue record is rewritten whole by every
  boundary that admits a packet
  ([open decisions and follow-up](proposals/society-cadence-and-runtime-revision.md#open-decisions-and-follow-up)).
- A fiscal execution receipt or historical-context change that does not fit
  the state byte budget still fails its boundary, and the fiscal caps are
  lifetime caps because the crate has no archive
  ([several actions per boundary](proposals/fiscal-throughput-and-authority.md#several-actions-per-boundary-g-44)).
- Deferred fiscal report parts are published only by the next boundary that
  changes the fiscal state, and the engine's cost of carrying published
  knowledge grows with every publication
  ([reports](proposals/fiscal-throughput-and-authority.md#reports)).
- An audit binding establishes attribution, not independence, and who
  appoints an auditor is left open
  ([audit bindings](proposals/fiscal-throughput-and-authority.md#audit-bindings-g-57)).
- The record versions that `rebound_by`, an audit binding, and a finding's
  `entered_by` name are not declared as required evidence, so a superseded
  one may no longer be provable after `seal_evidence`
  ([authority rebinding](proposals/fiscal-throughput-and-authority.md#authority-rebinding-g-48)).

Snapshot format 8, commitment format 4, checkpoint/evidence-journal format 4,
paged-checkpoint envelope format 4, and the hash algorithms are unchanged, and
the simulation core adds no persisted field: the keyed-draw index and the
boundary profile are never persisted or committed, and a placed person
creation encodes as it did in 0.14.0. The society root keeps schema version 2
and its shape, and the cohort exchange ledger keeps schema version 1: a
ledger without pressure revisions encodes to the same bytes. The resource
plugin state shape and `RESOURCE_STATE_FORMAT_VERSION` are unchanged.
`FISCAL_RUNTIME_SCHEMA_VERSION` stays 2: every new fiscal field is omitted
while unused, so the payload of a fiscal state written by 0.14.0 decodes and
encodes back to the same bytes. The state record around it is not the same:
its references now carry an `observer` entry for each observer's person, so
a record that 0.14.0 encoded with observers is refused when the run is
created and has to be built again with `FiscalState::into_record`. The
`fiscal_report` knowledge schema moves to version 2, and version 1 is no
longer registered.

Three plugin semantic identities differ from 0.14.0: `canwu-society`,
`canwu-resource`, and `canwu-fiscal`. The society descriptor gains the new
command, the internal ingress type, and its events. The fiscal descriptor
gains one event type on the settlement system, the person-availability read
on the aggregate and report systems, the `observer` reference role on the
state record schema, and the new report schema version. The semantic
identities of the other first-party plugins are unchanged.
Resource archive directories written by 0.14.0 do not decode, which affects
no run, because no 0.15.0 run can reach one. As with any version change, the
engine version in every checkpoint hash changes, first-party plugins that
take their plugin version from the crate version report a new one, and the
exact engine-version check rejects 0.14.0 saves; retain the 0.14.0 engine to
read them.

Version 0.14.0 is a pre-1.0 minor release. It replaces 0.13.3's day read with
a read of any window of simulated time (see the
[boundary window proposal](proposals/boundary-window.md)):
`SimulationView::boundaries_between(from, to)` returns `BoundaryWindow`, and
the host forms are `Simulation::boundaries_between`,
`CompactedSimulation::boundaries_between`, `Canwu::boundaries_between`, and
`CompactedCanwu::boundaries_between`. A boundary system declares how far back
it reads settled boundaries as the new public field
`BoundarySystemContract::boundary_schedule_horizon` (zero by default, at most
`MAX_BOUNDARY_SCHEDULE_HORIZON`, and only with the `canwu.core.boundary_schedule`
read); each system may look back only as far as its own horizon, the run keeps
settled boundaries for the longest declared one, and
`boundary_schedule_horizon` on `Canwu`, `CompactedCanwu`, `Simulation`, and
`CompactedSimulation` reports it. `boundaries_on_day` and
`DayBoundaries` are removed. The new contract field and the removal are
source-incompatible, so the release is a minor version. The field is omitted
from a serialized contract while it is zero, so plugin descriptors and semantic
hashes of systems that do not declare a horizon are unchanged. Snapshot format
8, commitment format 4, checkpoint/evidence-journal format 4, paged-checkpoint
envelope format 4, and the hash algorithms are unchanged; the ledger adds
nothing to saves or commitments. As with any version change, the engine
version in every checkpoint hash changes, first-party plugins that take their
plugin version from the crate version report a new one, and the exact
engine-version check rejects 0.13.3 saves; retain the 0.13.3 engine to read
them.

Version 0.13.3 is a patch release. It adds a read of the boundaries of one
simulated day, so a boundary system can count the boundaries its day has
settled, is settling, and still has queued, including those other sources
open, before it carries work into another boundary:
`SimulationView::boundaries_on_day` behind the new
`StateKey::core_boundary_schedule` read; the host forms
`Simulation::boundaries_on_day`, `CompactedSimulation::boundaries_on_day`,
`Canwu::boundaries_on_day`, and `CompactedCanwu::boundaries_on_day`; the types
`DayBoundaries`, `BoundarySummary`, `BoundaryIngressCount`,
`BoundaryIngressKind`, and `BoundaryIngressOrigin`; and in `canwu-time`,
`SimTime::day` and `SimTime::MINUTES_PER_DAY`. Only phased boundary systems
may declare the read: like `canwu.core.ingress`, it is refused for plugin
commands and synchronous event-driven systems, because it names other
plugins' queued work. The settled ledger is a runtime index derived from
the boundary and ingress journals and rebuilt on restore, so snapshot format 8,
commitment format 4, checkpoint/evidence-journal format 4, paged-checkpoint
envelope format 4, public type shapes, and the hash algorithms are unchanged,
and every change is additive and source-compatible. As with any version
change, the engine version in every checkpoint hash changes, first-party
plugins that take their plugin version from the crate version report a new
one, and the exact engine-version check rejects 0.13.2 saves; retain the
0.13.2 engine to read them.

Version 0.13.2 is a patch release. It adds public API calls that write and
restore the paged checkpoint, which `canwu-sim` already implemented:
`Canwu::prepare_paged_checkpoint`, `Canwu::from_paged_checkpoint_and_journal`,
and `Canwu::from_paged_checkpoint_and_journal_with_plugins`; the same three
calls and `journal_segment_since` on `CompactedCanwu`; and in `canwu-sim`,
`CompactedSimulation::from_paged_checkpoint_and_journal`, its `_with_plugins`
form, and `Simulation::from_paged_checkpoint_and_journal_with_plugins`.
[Format 8 state pages and decision history](#format-8-state-pages-and-decision-history)
describes them. Every change is additive and source-compatible. Snapshot
format 8, commitment format 4, checkpoint/evidence-journal format 4,
paged-checkpoint envelope format 4, public type shapes, and the hash
algorithms are unchanged. The engine version is part of every checkpoint hash,
so every run's checkpoint hashes, and the paged roots that record them, differ
from 0.13.1 exactly as they do across any version change, and first-party
plugins that take their plugin version from the crate version report a new
one. The exact engine-version check rejects 0.13.1 saves; retain the 0.13.1
engine to read them.

Version 0.13.1 is a patch release. Snapshot format 8, commitment format 4,
checkpoint/evidence-journal format 4, and public type shapes are unchanged. It
adds `SimulationView::replay_stable_domain_record_version`,
`canwu_military::MILITARY_REJECTION_EVENT`, and `OperationState::validate`,
and fixes these behaviors, which are visible to existing runs:

- A `Deferred` resolution no longer removes its ticket from the decision
  deadline index, so a deferred ticket expires at the first boundary after its
  deadline in live, restored, and replayed runs alike. Under 0.13.0 a live run
  kept such a ticket `Open` indefinitely, yet every later mutation was rejected
  as `ClosedTicket`; a person-availability sweep that tried to cancel it failed
  the boundary; and a run restored from a snapshot expired it and so diverged
  from the live run.
- A record's current version keeps its exact-version evidence after
  `seal_evidence`: `domain_record_version_evidence_exists`,
  `domain_record_version_is_current`, `domain_record_version`, and
  `evidence_time` resolve it in a sealed run as they do in full exact replay.
  Under 0.13.0 a sealed run lost that evidence with its establishing boundary,
  so it could reject a continuation that its exact replay accepted. A sealed
  non-current version still has no body or time.
- `canwu-production` admits an exact domain-record version as evidence only
  when it is the current version of its record: the realization evidence of a
  `CompleteExecution`, and every version a `StartExecution` or
  `CreateFacilityProject` cites or reads through a cited record.
  `AdvanceFacilityProject` no longer rereads a project's provider and
  technology evidence, which its creation validated, and still rechecks its
  resource evidence. Under 0.13.0 an earlier version was accepted while its
  evidence was retained, but the command was rejected, or its boundary failed,
  once `seal_evidence` had removed that evidence, so a compact run could
  diverge from its exact replay. Such an earlier version is now rejected in
  every run.
- `canwu-history-research` and `canwu-fiscal` resolve the exact versions they
  cite through `SimulationView::replay_stable_domain_record_version`, which
  returns a version's body and establishment time only when no seal can change
  them: for the committed current version, a version proposed earlier in the
  boundary and not superseded since, or an initial-scenario version. Every
  exact domain-record version a historical assessment command names (its
  subject, contradictions, supersessions, and record-version citations) must
  resolve through it when the command is admitted. Settlement no longer
  re-checks that evidence, so a later update to the subject cannot fail the
  boundary, and an identical resubmission of a recorded assessment stays a
  no-op. Each external evidence version a fiscal execution receipt cites must
  resolve the same way when the receipt settles, and
  `enqueue_execution_receipt` rejects one that would not; an identical resent
  receipt settles unchanged before its evidence is checked. If a cited
  evidence record changes after the receipt is enqueued and before it
  settles, the settling boundary fails and the due receipt cannot be
  cancelled, so receipts should cite create-only evidence kinds. As with
  production, an earlier version that 0.13.0 accepted only while its evidence
  was retained is now rejected in every run, so an assessment can no longer
  name a superseded version that the scenario did not provide. Generic
  history-research citations, such as events and boundaries, are still
  checked against retained evidence and remain a known way for a sealed run
  to differ from its exact replay.
- `canwu-military` no longer panics or jams its queue. A successful special
  operation completes and returns the force to its start as `Ready`, instead
  of panicking. Apart from host setup errors, admission returns only errors
  the engine records as rejected attempts. A command that fails in phase 7,
  including a stale `expected_force_revision`, a duplicate ID, a missing
  opposing force, or an over-long operation ID, becomes a `Rejected` ledger
  outcome and a `canwu.military.ingress_rejected.v1` event
  (`MILITARY_REJECTION_EVENT`); a bad provider acknowledgement only emits that
  event. Two provider acknowledgements due in one boundary now compose,
  reports skip dead commanders and send one knowledge batch per commander (at
  most 64 commanders per boundary), and combat losses come off subunits in ID
  order, so a force that has fought still validates. Under 0.13.0 each of
  these failed the boundary, and every later boundary failed the same way. A
  failure in a tick the plugin scheduled for itself still fails the boundary.
  Authority is tightened: `CreateForce` must name the issuer as commander,
  force and occupation commands require the current commander,
  `AssignCommander` rejects a missing or dead commander, `AdvanceTick` sent as
  a command is rejected, and hosts can no longer enqueue the internal
  `military_command_v1` packet. `MAX_RECORDS` (4,096 records per kind over a
  run), `MAX_COMPOSITION_ENTRIES` (at most 64 branch profiles, 64 tactics, and
  64 terrain modifiers in a ruleset), and `MAX_OPERATION_PARTICIPANTS`
  (distinct forces) are now enforced. Admission validates the installed
  ruleset, so a ruleset over these limits rejects every military command as
  `InvalidPayload`.
- `canwu-fiscal` admission rejects a bad command instead of failing the
  boundary. Under 0.13.0 a stale procedure revision, a missing quote, a quote
  of an undeclared kind, a remission naming an unknown assessment, an unknown
  scope, or a malformed action ID failed the boundary, and every later
  boundary failed the same way with time and revision frozen. Admission no
  longer checks the revision; settlement records a stale action as a
  `Rejected` outcome, which consumes its action ID and advances the procedure
  revision like any settled action, so a client retries with a new action ID.
  A missing assessment, scope, or audit target is rejected as
  `EntityNotFound`, and so is a commutation quote of an undeclared kind or one
  that does not resolve through `replay_stable_domain_record_version`, such as
  a superseded version that the scenario did not provide. A malformed action
  or binding ID is rejected as `InvalidPayload`. A missing fiscal catalog or
  state still fails the boundary, as a host setup error.
- `canwu-resource` checks the exact versions it cites against the
  current-version provenance index rather than retained evidence, so a sealed
  run admits exactly what its replay admits. The authority evidence of
  `IssueAccessGrant` (0.13.0 accepted any available exact version), the
  eligibility-envelope evidence of an `Acquire`, and adapter packets that name
  a force-supply record must cite the record's current version; an `Acquire`
  whose eligibility evidence is no longer current when it settles fails that
  boundary. A production output batch's pinned provider source, a
  certificate's locked targets, and a force `Consume` may cite an earlier
  version, which is checked only for consistency with the current version (an
  earlier version number and establishing source); a force `Consume` must
  keep as its consumer evidence the exact force version its certificate
  locked. Under 0.13.0 output settlement read the retained bodies of those
  earlier versions, so a sealed production run stalled when its output
  settled. `SimulationView::current_domain_record_version` also accepts the
  administrative domain-record read.
- The economy and force-supply reference integrations no longer read
  historical record bodies that a seal can remove. Requisition coordinator
  commands, force supply observations, and route and price observations cite
  the current version of the record they name; other observation source
  versions are checked only for consistency with the current version. The
  economy plugin reads live state, or the resource package archive for an
  archived record, instead of a cited body, and a second intent holding the
  same lock can no longer change a local economy the first one already
  changed. A force-supply resource outcome or externality packet whose cited
  version is no longer current when it applies fails its boundary, so a host
  cites the version current when it enqueues a packet that is due at once.
  Under 0.13.0 a sealed run of the requisition saga could stall or diverge
  from its exact replay. The grain loop also applies each month's resilience
  and force postures in the month they were chosen rather than a month late,
  and its requisition branch applies its local cost.

The production, history-research, fiscal, military, resource, economy
reference (its plugin and its typed-evidence adapter), and force-supply
reference plugin semantic identities change. The engine version is part of
every checkpoint hash, so every run's checkpoint hashes differ from 0.13.0; a
run in which a deferred ticket was still open when a boundary passed its
deadline also records the ticket as `Expired`, which changes its decision
commitment. The exact engine-version check rejects 0.13.0 saves; retain the
0.13.0 engine to read them.

Version 0.13.0 shipped the second and final release group of the
[downstream grand-strategy gap set](proposals/downstream-grand-strategy-gap-set.md);
only the §29 series items remain future work. Every contract is additive:

- `canwu-core`, re-exported by `canwu-api`: `EvaluationTraceRecord` and
  `EvaluationTerm`, the application-neutral explanation of how one rule
  produced one integer result for one subject at one boundary.
- `canwu-sim`, re-exported by `canwu-api`: rule-evaluation traces recorded by
  the `RecordEvaluationTrace` boundary directive from phase 7 or phase 12 into
  `BoundaryRecord::evaluation_traces` (`BoundaryEvaluationTrace`), bounded per
  boundary by the run configuration's `EvaluationLimitsV1`
  (`RunConfiguration::with_evaluation_limits`) and failing the boundary with
  `EvaluationTraceLimitExceeded` when exceeded. Transition manifests add the
  `RegisterTransitionManifest` and `StageTransitionWrite` directives, the
  `canwu.core.transitions` state key, `TransitionManifest`,
  `TransitionParticipant`, `TransitionRecordVersion`, `TransitionManifestId`,
  `PendingTransitionManifest`, and a phase-11 audit recorded as
  `TransitionAuditRecord` (`Committed` or `Expired`) on the boundary record and
  receipt; a partially staged manifest fails the boundary with
  `TransitionParticipantMissing` and a wrong expected version with
  `TransitionVersionMismatch`. Pending manifests persist in
  `SimulationSnapshot::pending_transition_manifests`.
- `canwu-api`: `CanwuViewer::evaluation_traces` with the evidence-free
  `EvaluationTraceView` and `EvaluationTermView`, and
  `pending_transition_manifests` on `Canwu` and `CompactedCanwu`.
- `canwu-decision`: a ticket's `parent_ticket` may also name a terminal ticket
  whose assigned controller is bound to the same non-empty seat as the new
  ticket's controller, so a successor continues a predecessor's decision.
- `canwu-resource`: delegated access grants (`ResourceAccessGrantV1`, the
  `IssueAccessGrant` and `RevokeAccessGrant` requests, the
  `ResourceDemandSourcePolicyV1::Granted` source policy, grant-backed
  transfers, and the holder-bound `resource_access_grant_status` read). A
  granted debit settles only in a boundary whose time equals its certified
  lease time, and the grant must be current then.
- `canwu-transport`: capacity pools and deterministic booking allocation
  (`TransportCapacityPoolV1`, `CapacityBookingRequestV1`,
  `allocate_capacity_bookings`, `BookingAllocationV1`,
  `CapacityBookingAllocationEvidenceV1`, `CapacityAllocationFailureV1`),
  booking requests on an execution, booking confirmation or cancellation
  before the booking window opens, execution cancellation, arrival settlement
  for an execution without a delivery attempt, and a terminal seizure after
  which an execution can only be closed. `TRANSPORT_SEMANTIC_VERSION` is `canwu-transport.v5`.
- `canwu-movement` (new crate): `MovementPlugin`, the movement lifecycle
  extension that owns transport executions and capacity pools in one
  `MovementState` record, settles legs at their due times, allocates pools in
  phase 7, and publishes holder-relative movement reports. It never draws
  randomness.
- `canwu-correspondence`: delegated carriers (`delegate_carrier_v1`,
  `CarrierDelegationRequest`, `InitiateCorrespondenceRequest::carrier_delegation`,
  `CorrespondenceIntent::carrier_authority`), recorded by the plugin as the carrier's current delegation for each sender
  (citable from the next boundary, replaced by a newer delegation); the terminal
  `CorrespondenceIncidentKind::CarrierSeized` incident; and the carrier's
  `attempt_report` knowledge schema.
- `canwu-information`: `AuthenticityFinding` on `InterpretationPayload`.
- `canwu-law`: weighted and unit-block procedure stages (`seat_weights`,
  `block_of_seat`, `block_threshold`, and the `status-quo` and
  `casting-seat:<seat>` tie-breaks) and the advisory
  `ProcedureStageKind::Consultation`.
- `canwu-society`: policy-pressure provenance (`PolicyPressure::issuer`,
  `decision_version`), the `cohort_headcount_rebase_v1` ingress, the internal
  `society_lifecycle_delta_v1` ingress, and the queued phase-12 society intake.
- `canwu-culture`: the new `CultureBoundaryPlugin`, which settles the culture
  lifecycle in a Monthly phase-7 system, admits `culture_exposure_v1` batches,
  and hands society deltas to the society plugin. `CulturePlugin` and its
  host-driven flow are unchanged.
- `canwu-technology`: an optional `external_source` on practice transmission
  opportunities (`ExternalTransmissionSourceV1`).

New enum variants (including `ErrorCode`, `BoundaryDirective`,
`ResourceOperationRequestV1`, `ResourceOperationKind`,
`ResourceDemandSourcePolicyV1`, `CorrespondenceIncidentKind`,
`ProcedureStageKind`, and `TransportError`) and new public struct fields (for
example on `RunConfiguration`, `BoundaryRecord`, `BoundaryReceipt`,
`SimulationSnapshot`, `ResourceState`, `ResourceTransfer`,
`InitiateCorrespondenceRequest`, `CorrespondenceIntent`,
`InterpretationPayload`, `ProcedureStageDefinition`, `PolicyPressure`, and
`TransmissionOpportunityPayload`) are source-incompatible: exhaustive matches
and struct literals must be updated, so the release is a pre-1.0 minor version.
New serialized fields are omitted while empty or at their default, and runs
that never register a manifest or record a trace hash exactly as before.
Snapshot format 8, commitment format 4, and checkpoint/evidence-journal format 4
are retained.

The resource, correspondence, information, society, technology, and law plugin
semantic identities change. `MovementPlugin` and `CultureBoundaryPlugin` are new
plugin identities. The `CulturePlugin`, production, fiscal, military,
history-research, and reference-world plugin semantic identities are unchanged. Existing law plans keep their canonical encoding and
content hash.

Version 0.13.0 also fixed these behaviors, which are visible to existing runs:

- A live production completion now settles its output. The resource side of an
  execution's completion lease locked the production runtime at the version
  current when the lease was granted, so a live completion could not settle its
  credit on 0.11 or 0.12; the credit now cites the version production pinned
  as the execution's output source.
- `AmendDemand` can no longer change a demand's lifecycle status, rejection
  reason, or requester; such an amendment is a recorded rejection instead of a change that
  jammed later boundaries.
- A law procedure stage that stops accepting ballots expires its pending seat
  work; a late seat response is recorded as a rejected outcome instead of
  failing the plugin boundary; and the pre-settlement budget check counts
  ticket work emitted at the exact deadline minute.
- The society Daily boundary after an applied cohort transfer no longer fails:
  applying a transfer invalidates the derived aggregates, mobilization
  candidates, and projections it affects, and a transfer's digest binds only
  the state the transfer depends on. An initial scenario cannot seed queued
  society ingress, and a restored snapshot's queue is validated like admitted
  packets.
- Snapshot restore accepts initial domain records that reference entities
  listed only in `Scenario::entities`, as the live state check already did.

Exact engine-version and plugin-descriptor checks still apply: a 0.12.0
snapshot must not be relabeled or loaded into 0.13.0; retain the previous
engine or use an explicit application-owned export. `canwu-movement` joins
publish group 6, so all 24 publishable library crates move to 0.13.0 together.

Version 0.12.0 shipped the first release of the
[downstream grand-strategy gap set](proposals/downstream-grand-strategy-gap-set.md).
Every contract is additive:

- `canwu-sim`, re-exported by `canwu-api`: core person availability
  (`PersonAvailability`, `LifeState`, `CustodyState`) changed only by the
  `SetPersonAvailability` boundary directive. Commands from an unavailable
  issuer are rejected with `IssuerUnavailable`; decision tickets whose person
  decision maker or controller authority person is unavailable cannot be
  opened, prepared, or resolved (`DecisionMakerUnavailable`,
  `IssuerUnavailable`), and open ones are cancelled at the end of the boundary
  that made the person unavailable (`decision_maker_unavailable`,
  `controller_authority_unavailable`). Runtime person creation adds
  `CreatePerson`, `PersonDraft`, and correlation-keyed `created_persons`
  receipts. Queued plugin ingress can be withdrawn before its due time through
  `cancel_plugin_ingress`, `cancel_permitted_plugin_ingress`, or the
  `CancelPluginIngress` directive, journaled as
  `IngressPayload::PluginCancellation`.
- `canwu-decision`: `GuardedUtilityPolicy`, `RuleChoice::Exclude`,
  `DecisionStage`, `DecisionOutcome::PendingRandom`, the controller opt-in
  `random_tie_break`, `DecisionPolicyIdentity::semantic_hash`, and ticket
  `parent_ticket` lineage.
- `canwu-resource`: account-level `RecordLoss`, atomic `BeginExchange`,
  same-place `AcceptLocal` gated by the host-declared
  `ResourceAccount::place_scope`, and loss observations in holder reports.
- `canwu-production`: realized output at `CompleteExecution`, bounded by
  `ProcessRevision::max_realized_per_mille` and the process's declared
  realization evidence kinds.
- `canwu-fiscal`: an acting actor admitted while its exact authority basis
  record version is current (`FiscalPlugin::with_authority_basis_kinds`).
- `canwu-transport`: the `PersonsGroup` subject role, `HandoffKind::Seizure`,
  and the `ExternalCondition` itinerary revision reason.
- `canwu-correspondence`: `planning_snapshot_from_holder_knowledge`, its pure
  form `planning_snapshot_from_knowledge_result`, and `KnowledgeReadCutDigest`.

New enum variants (including `ErrorCode`, `DecisionAttemptErrorCode`,
`BoundaryDirective`, `IngressPayload`, `RuleChoice`, `DecisionOutcome`,
`ResourceOperationRequestV1`, `ResourceOperationKind`,
`ResourceTransferDispositionV1`, `MovementSubjectRole`, and
`ItineraryRevisionReason`) and new public struct fields (for example on
`BoundaryRecord`, `BoundaryReceipt`, `SimulationSnapshot`, `DecisionTicket`,
`DecisionTrace`, `DecisionControllerBinding`, `ResourceAccount`,
`ProcessRevision`, `FiscalAuthorityBinding`, `Handoff`, and the
`CompleteExecution` operation) are source-incompatible: exhaustive matches and
struct literals must be updated, so the release is a pre-1.0 minor version. New
serialized fields are omitted while empty or at their default, so records that
do not use a contract keep their canonical encoding and hashes. Snapshot format
8, commitment format 4, and checkpoint/evidence-journal format 4 are retained.
The resource, production, and fiscal plugin semantic identities change, as does
the resource holder-report knowledge schema; `TRANSPORT_SEMANTIC_VERSION` is
`canwu-transport.v4`; the correspondence plugin semantic hash is unchanged.
Host-authored decision ingress that carries random draw evidence is now
rejected, both live and on load: only a boundary `ResolveDecisionRandomly`
resolution may produce draw evidence, for random-policy controllers and
guarded-utility tie-breaks alike. Exact engine-version and plugin-descriptor
checks still apply: a 0.11.1 snapshot must not be relabeled or loaded into
0.12.0; retain the previous engine or use an explicit application-owned export.
The documented publish order now lists every publishable crate, including
`canwu-law` and the military crates `canwu-military` and
`canwu-military-reference-content` (last published at 0.10.0), so all 23
publishable library crates move to 0.12.0 together.

Version 0.11.0 added a persisted source policy to resource demands: `Pooled`
retains shared-pool behavior, while bounded `ExactAccounts` names lawful
requester-custodied sources. Admission, amendment, allocation, restore and
replay validate that policy before reservation; there is no silent fallback to an
unlisted account. This public Rust field is an additive semantic capability but
struct literals are source-incompatible before 1.0, so the release is a minor
version and retains snapshot format 8. The resource plugin semantic identity
changes. A 0.10.1 snapshot must not be relabeled or loaded into 0.11.0; retain
the previous engine or use an explicit application-owned export. A downstream
application's pinned registry version does not change with this local checkout.

Version 0.10 adds optional resource, production, reference economy-content,
force-supply, and runnable economy-reference packages. They are built above
`canwu-api`; the simulation core gains no production, market, resource, or
military-doctrine semantics. The release retains format 8. Exact plugin
descriptors and semantic hashes make a 0.9 save intentionally incompatible
with a 0.10 run that enables the new packages, and no implicit migration is
provided.

Version 0.9 added the public Random decision policy, random option-weight and
draw-evidence fields, a decision-ticket random-operation target, and a
boundary-generated random resolution directive. These additions change public
Rust exhaustive matches and struct literals, so they require a pre-1.0 minor
version bump. The snapshot format number remains 8, while the exact
`engine_version` continues to make 0.8 and 0.9 snapshots intentionally
non-interchangeable; applications must use an explicit export if they need to
carry state across that engine boundary.

Format 8 keeps the exact decision-ingress commitment and adds explicit plugin
descriptor versioning, typed decision-history locations, canonical domain-record
primary/reverse/successor commitment roots, and content-addressed state-page
prepare/store/verify contracts. Format-7 snapshots, replay journals,
checkpoints, evidence segments, and plugin descriptors therefore require the
0.7 engine or an explicit application-owned export; the 0.8 runtime rejects
them before constructing mutable state.

The runtime no longer contains `migration.rs` or `legacy_v4.rs`. An older
snapshot must not be silently relabeled as format 8, and a legacy replay
journal cannot be promoted to exact replay.

Random streams persist their reduction algorithm. Existing
`SplitMix64V1` streams retain their historical modulo reduction, while new
streams use `SplitMix64V2`, which applies unbiased rejection sampling. This
keeps old format-7 journals replayable while making the current behavior
explicit in the persisted state.

## Format 8 state pages and decision history

`StatePageBlob` is the canonical uncompressed page envelope. Its `page_id` is
the domain-separated BLAKE3 hash of the bytes; hosts may store it in any
backend, but `StatePageProvider` must return the exact bytes or the runtime
returns `state_page_unavailable`. `prepare_state_delta` and
`verify_state_delta` are deterministic and idempotent: they do not mutate the
authoritative simulation revision or replay journal.

The paged-checkpoint envelope format is `4`. It stores a compact
`SimulationCheckpoint`, not an unaudited state-only snapshot. Restoring a
checkpoint whose journal cut is non-empty requires the exact contiguous
evidence prefix through `from_paged_checkpoint_and_journal`; the empty-journal
shorthand is valid only for a zero cut.

Hosts write and restore paged checkpoints through the public API.
`Canwu::prepare_paged_checkpoint(source, provider)` returns a
`PreparedPagedSimulationCheckpoint` whose delta leaves out the pages the
provider already holds. A runtime restored from a paged checkpoint also
leaves out the archived decision pages it never loaded, so its provider must
already hold every page of the checkpoint it was restored from.
`store_and_verify` stores the delta and checks only its new pages and the
root; `StatePageRetentionLedger::prepare` and `verify` check a checkpoint's
complete page set.
`Canwu::from_paged_checkpoint_and_journal(checkpoint, provider, segments)`
and `from_paged_checkpoint_and_journal_with_plugins` restore it from the
provider and the evidence prefix, which a host can collect as it goes with
`journal_segment_since`. Every segment must advance at least one journal, so
a host skips a segment whose start equals its end. Preparing changes nothing:
the authoritative revision, the checkpoint hash, and every journal are
unchanged. The checkpoint carries no evidence records; apart from compact
continuation metadata, such as one archived-segment header per seal, its size
follows current state rather than the length of the run, and each delta holds
only the changed pages. Preparing can still read retained evidence, and a
restore still validates the whole evidence prefix.

`CompactedCanwu` offers the same calls. Its evidence prefix is the host's
sealed segments in cursor order followed by `journal_segment_since` the end of
the last one. A compact restore needs the `_with_plugins` form whenever the
checkpoint names a plugin, and keeps the whole supplied prefix as retained
evidence. Its next seal therefore returns one segment from the zero cut that
replaces every earlier sealed segment: prefixes for later checkpoints start
from that segment, and only checkpoints taken before it still need the
earlier ones. The flat `CompactedCanwu::from_checkpoint_and_journal` behaves
the same way. A paged root also commits to which evidence is sealed, so it is
not a state identity: any restore from sealed segments, through `Canwu` or
`CompactedCanwu`, keeps the original checkpoint hash but gets a different
paged root, which a later seal does not bring back. A runtime that has never
sealed evidence restores to the same paged root.

Decision history is queried by `DecisionHistoryKey` (`Ticket`, `Attempt`, or
`Trace`) and reports `Hot`, `Archived`, `Unresolved`, or `Absent` through
`DecisionHistoryLocation`. Terminal tickets, attempts, and traces can move to
verified archive blobs through canonical maintenance ingress. The compact
checkpoint keeps a bounded hot decision page plus a two-level locator
directory: 4,096 stable hash-prefix buckets, each split into 16 deterministic
subsegments. A segment is capped at 64 entries and 1 MiB; unchanged pages are
reused by content address. The locator page table is itself chunked into
authenticated directory pages of at most 1,024 page references, so the root
manifest remains below the 4 MiB state-page limit at one million keys. An exact
lookup loads exactly one locator segment from a provider. The hot-history root is maintained incrementally from count, XOR, and
modular-sum digests and is rebuilt and verified on restore. Missing pages return
`DecisionHistoryUnavailable`, never `Absent` or an empty success. Verification
produces a provider-authenticated full replacement for every touched locator
page, bound to its previous page ID. Boundary commit therefore needs no provider
read, is replay-safe, and can append into an existing segment after a root-only
restart without discarding earlier receipts.
Before hot-state validation, paged restore derives the exact archived ticket or
trace references still named by hot traces, resolved tickets, and accepted
attempts, then authenticates only those locator pages against the committed
directory. Partially archived dependency graphs therefore restart correctly
without loading unrelated history.
Restore rejects noncanonical locator bucket/segment placement and any archived
locator or terminal payload duplicated in hot metadata. Repeat delta
preparation reads only directory pages for changed locator segments rather than
walking all 65,536 possible pages.

Offline GC starts from `ArchiveReachabilityManifest`. The kernel contributes
retained state pages, evidence segments, decision locator pages, pending
maintenance locators, and decision blobs. Every frozen plugin archive
participant extends the same manifest automatically; callers do not append law
marks manually. The law plugin contributes committed or leased content, blob,
membership, effective-time, and recorded-time page IDs. The retention ledger
derives and verifies the exact transitive page closure from the provider,
persists `Prepared`, `Verified`, `DurableIngress`, and terminal root handles
across restart, interlocks each ownership handoff with the active GC epoch, and
keeps a pending handle as a new-object delta plus the proposed current-page
closure while the previous committed root protects older data. Commit moves
the prior object closure into the new root, retires the superseded root, and
clears the terminal handle payload. Root-only restore and overlapping-root
tests prove that shared pages and plugin marks remain protected after restart. Internal
plugin ingress may also carry authenticated archive-retention roots. A pending
verified legal transition carries one directory root rather than a
history-sized list. The law reachability participant authenticates and expands
that root into blob, membership, and temporal objects before mark/sweep.
Snapshot/restart preserves the root; applying or terminally rejecting a stale
item transfers or releases it deterministically.
The legal commit itself binds the exact directory root, object count, shard,
token, source root, and expected record versions; neither a caller-provided
summary nor a different authenticated tree can be substituted.
The synchronous helper authenticates the store retention handle and complete
root closure before mutation, applies to a detached clone, finalizes retention,
and only then swaps the live runtime. Canonical ingress records terminal
outcomes by retention handle until the host finalizes the store from the
authoritative reloaded runtime and a private acknowledgement retires that
recovery metadata. Multiple archive commits in one boundary therefore remain
independently recoverable after restart.

The legal archive object remains format `1`; its authenticated membership and
bitemporal index is format `2`. Format `2` uses the full 16-bit deterministic
bucket space and rejects any membership or temporal page above 64 entries or
1 MiB before storage or root admission. A dense effective-time or recorded-time
cell is represented by an ordered vector of authenticated page segments, so 65
or more versions in one cell remain exact instead of overflowing one page.
Provider-backed temporal queries stream those segments and enforce candidate,
intersection, provider-call, segment, and decoded-byte budgets during I/O;
one query-wide meter covers directory, membership, temporal, and blob reads
across every shard. Pathological overlap fails before an unbudgeted next
segment is read.

Generic domain records use four canonical Patricia roots: primary records,
reverse references, successor edges, and predecessor edges. Forks and rollback
captures share these roots. Incremental checkpoints stop at provider-known
subtree pages, so changing one record emits only its missing Patricia paths and
the bounded manifest path rather than reserializing every record. The paged
checkpoint builder constructs its compact checkpoint body without first
cloning the full domain-record and decision payloads. Boundary proposal
validation likewise filters empty stages first, overlays only changed records
onto a structurally shared root, and validates the affected reference closure.

Plugin descriptors also persist owner-authorized maintenance dependency
resolver declarations. A cross-plugin retirement commit must include the exact
target schema owner and every declared dependent owner. Each proposal is bound
to the plugin semantic hash and may mutate only schemas owned by that plugin;
the complete proposal set is validated against one source domain root and
applied atomically through replay-visible maintenance ingress.
Plugin-owned maintenance packets use registrar-issued opaque internal-ingress
permits; ordinary host-authored plugin ingress cannot forge a verified archive
commit. Applied and post-admission stale maintenance both produce chained
terminal records. A stale item is a successful terminal no-op, not a boundary
rollback that can retry forever. Plugin descriptors persist the exact internal
ingress names so this authority and pending-retention ownership survive restart.

## Self-contained exact replay

`ReplayJournal` is the complete replay boundary. It carries the canonical
initial scenario, declared run identity, run configuration, plugin descriptors,
authority root, commands, attempts, ingress, boundaries, random draws, and
final revision/checkpoint commitments. `replay_from_journal(plugins, journal)`
does not accept a second scenario supplied by the caller; the scenario in the
journal is authoritative and is validated against the manifest.
`replay_from_journal_json` is the strict JSON counterpart and rejects unknown
fields recursively before replay begins.

Executable policy implementations are not replay inputs. Decisions, outcomes,
and evidence already admitted to the journal are replayed as records.
`DecisionPolicyKind::Random` therefore does not execute an RNG during replay.
Its format-8 evidence consists of an operation-keyed draw targeting the exact
ticket version, a `DecisionSelection` outcome, canonical option weights in the
decision trace, and boundary-generated decision ingress. New optional random
evidence fields remain absent on historical non-random decision traces. Since
0.12.0, a guarded-utility random tie-break uses the same evidence, with weights
naming only the pending near-equivalent candidates and the trace recording the
`Random` stage; the stage, fired-guard, and parent-ticket fields are absent on
traces that do not use them.

Since 0.13.0, rule-evaluation traces, transition-manifest registrations, and
transition audits are hash-chained boundary evidence. Exact replay regenerates
and compares them with the rest of the boundary, snapshot validation rebuilds
the pending manifests from that evidence, and sealing archives traces with
their boundary records. A trace is never read back as state, so replay needs no
separate trace input.

## Durable outbox

Boundary emissions are exposed through `Canwu::outbox_entries()`. Each entry
has a stable `delivery_id` derived from the run manifest, boundary, event, and
emission index. The host application must deliver entries at least once and
deduplicate by `delivery_id`. Exact replay regenerates the same outbox
identity; it does not re-send external effects.

In compact mode, `CompactedCanwu::outbox_entries()` returns entries from the
retained evidence tail. Once evidence is sealed, the caller owns the returned
`EvidenceJournalSegment` and must keep its boundary emissions with the host's
delivery/acknowledgement state; compaction does not acknowledge or deliver an
external effect on the host's behalf.

## Granularity boundary

The engine exposes the domain-neutral `SimulationGranularity` enum:

| Value | Meaning |
| --- | --- |
| `aggregate` | A coarse aggregate or population-scale state. |
| `group` | A bounded social, institutional, military, or organizational group. |
| `actor` | A person or other principal with its own knowledge and authority. |

These are engine simulation levels, not a fixed historical ontology. A host
game may map them to its own terms. In Celestial Mandate, for example,
`aggregate` can map to Population, `group` to Special Group, and `actor` to
Character. That mapping belongs in a CM reference integration or host adapter,
not in Canwu core.

## Reference integrations

Southern Ming and WWII are content and ruleset integrations for Celestial
Mandate. They are not Canwu adapters and are intentionally absent from this
repository. Canwu provides the generic state, authority, boundary, evidence,
granularity, persistence, replay, and outbox contracts that those integrations
consume.

## Source compatibility

The 0.8 change removes caller-supplied replay wrappers from the public facade
and adds schema-declared identity-only evidence dependencies plus compact,
Merkle-bound plugin-ingress provenance.
Use the constructor APIs for new runs, `snapshot`/`checkpoint` for persistence,
`replay_from_journal` for exact replay, and `outbox_entries` for host delivery.
Downstream crates must update their code to these contracts; no deprecated
alias is retained before 1.0.


Version 0.11.1 is a patch release. It fixes completion-lease abort and release cleanup so every released held or prepared grant is removed from the bounded expiry index before validation; snapshot format and public type shapes remain unchanged.
