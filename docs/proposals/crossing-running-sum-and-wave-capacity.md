# Crossing interception by running sum, and a wave size per crossing

Status: implemented for 0.31.0 in `canwu-military` (downstream gaps G-126 and
G-115). Not yet released.

## Problem

G-126, as filed:

> **Mode:** `InterceptMode::RunningSum`, with no draw: the crossing record keeps `intercept_sum_bp`, starting at 5,000
> (half a step, so the count rounds to the nearest); each wave adds its `intercept_bp` clamped to 0..=10,000, and
> the wave is intercepted when the sum passes a multiple of 10,000 (`(sum + score) / 10_000 > sum / 10_000`).
> `Threshold` and `KeyedDraw` are unchanged. **Acceptance (Canwu test):** 16 waves at 2,020 intercept exactly waves
> 3, 8 and 13; a wave at 10,000 is intercepted every time and a wave at 0 never; waves at 5,020 alternate from the
> first; a save and continue in mid-crossing keeps the sum; two crossings in one boundary keep their own sums.

A host that holds its draws runs `Threshold`, which judges each wave alone:
a score below the threshold never intercepts, however many waves cross.

G-115, as filed:

> **Field:** a per-crossing wave capacity, for example on `OrderCrossing` or a `ReviseCrossing` command, read in place
> of the rulebook's. **Acceptance (Canwu test):** two crossings in one boundary with different `wave_men` carry each
> its own wave.

`CrossingRulesV1.wave_men` is one figure for every crossing of a run, so a
crossing cannot carry what its own boats lift, and a defender who withdraws
boats cannot shrink the crosser's wave.

## Contract

### Running-sum interception (G-126)

- `InterceptMode::RunningSum` is a third rulebook mode. `Threshold` and
  `KeyedDraw` are unchanged. The mode needs no new rulebook field and
  validates as the other modes do.
- `CrossingStateV1.intercept_sum_bp: u64` starts at
  `INTERCEPT_SUM_START_BP` (5,000) on every new crossing, in every mode.
- `intercept_running_sum(sum_bp, score) -> (sum, intercepted)` is the whole
  rule: the score is clamped to `0..=10_000` and added, and the wave is
  intercepted when `(sum + score) / 10_000 > sum / 10_000`. It draws
  nothing.
- A wave is judged where the other modes already compute a score: an
  eligible interceptor is present (control at least `min_control_bp`, not
  the crossing force, active, with men, not engaged) and a fight is possible
  (both condition inputs, room for an engagement, the crossing force not
  engaged). Only a judged wave under `RunningSum` advances the sum. A wave
  that is not judged, a closed river, or a zero wave leaves the sum alone.
  Under `Threshold` and `KeyedDraw` the sum stays at 5,000 unless the host
  sets it; it is kept but not read.
- An intercepted wave opens the ferry fight as the other modes do.
  `WaveV1.intercept_bp` records the unclamped score, and `WaveV1.draw` is
  `None`.

### Wave size per crossing (G-115)

- `OrderCrossingV1.wave_men: Option<u64>` and
  `CrossingStateV1.wave_men: Option<u64>`. `None` (or the field left out of
  the JSON) reads the rulebook's `crossing.wave_men`. A value is read in its
  place: the wave is `min(remaining men, capacity)`, and the river band
  scales it as before (`Hard` by `hard_river_wave_bp`, `Closed` to 0).
- `MilitaryCommandV1::ReviseCrossing` gains `wave_men: Option<u64>`, which
  sets the crossing's capacity for its next wave. Like every revision, it
  advances the crossing's `host_revision`.
- Only a trusted issuer (the host) sets `wave_men`, on the order and on a
  revision. A wave is the crosser's hulls' lift less any cut the far bank
  makes (收船), a fact of the world the host computes (CM Design ruling (a),
  2026-12-10). An order or revision from any other issuer that carries
  `wave_men` is a recorded `InvalidAuthority` rejection. After a host cut,
  no revision restores the lift. An actor's order without `wave_men` reads
  the rulebook's figure as before.
- The engine keeps no memory per ferry. A new crossing ordered by an actor,
  including one after a `CancelCrossing`, reads the rulebook's figure and
  starts its sum at 5,000. **The host's duty:** on every new crossing at a
  ferry where a cut or a running sum stands, revise its `wave_men` and its
  `intercept_sum_bp` before its first wave, or issue the order itself with
  `wave_men`, or turn on `wave_awaits_host` (below).
- `ReviseCrossing` gains `intercept_sum_bp: Option<u64>` (CM Design ruling,
  2026-12-10), so the host can carry a sum across a cancel and re-order.
  Only a trusted issuer sets it; any other issuer that carries it gets a
  recorded `InvalidAuthority` rejection. A value below 5,000 or above
  `MAX_INTERCEPT_SUM_BP` (5,000 + 10^4 × `u32::MAX`, the most a crossing
  reaches on its own) is refused at admission (`ValueOutOfRange`); both
  edges are accepted. Record validation allows up to twice the ceiling, for
  the waves sent after a host value. Only the sum modulo 10^4 decides which
  wave is caught, so a host that keeps its sum modulo 10^4 sends a phase
  below 5,000 as phase + 10,000. It may travel in the same command as
  `wave_men`.
- New opt-in rulebook flag `CrossingRulesV1.wave_awaits_host: bool`
  (`false` when the key is left out, which is the 0.30.0 behaviour). When it
  is `true`, a crossing whose `wave_men` no trusted issuer has set passes
  each wave slot as on a closed river: `next_wave_at` advances, nothing
  lands, nothing is rejected, and the sum does not move. From the first slot
  after the host sets `wave_men` (by a trusted `ReviseCrossing`, or by a
  trusted `OrderCrossing` that names it), waves carry the host's figure.
  This is the fail-safe for the duty above: a crossing the host has not yet
  priced cannot land on the rulebook's figure.
- A waiting crossing never expires. It stays `Open`, holds its force (not
  free) and an open-crossing slot, and writes its record and a progress
  report at each passed slot, until the host sets its `wave_men`, the
  force's controller cancels it, or the force is lost. The crossing report
  does not say why it waits.
- Zero is a valid capacity, on the order and on a revision. A zero wave
  passes its slot exactly as a closed river does: no wave is sent,
  `waves_sent` and `landed` do not move, `next_wave_at` advances by
  `wave_minutes`, and the boundary stands.
- A capacity above `MAX_COMPONENT_MEN` is refused at admission
  (`ValueOutOfRange`), as the rulebook's own figure is.

## Alternatives rejected

- A sum kept modulo 10,000: it decides the same, but the row names the
  running total, and a host may read it. The sum cannot saturate: a host
  value is bounded by `MAX_INTERCEPT_SUM_BP` at admission, and the waves
  after it add at most as much again, far below `u64::MAX`.
- Advancing the sum in every mode: harmless, but it changes the records
  `Threshold` and `KeyedDraw` runs write each wave for no reader. Outside
  `RunningSum` the sum stays at its start unless the host sets it.
- A separate `ReviseWaveCapacity` command, or a `Set`/`UseRulebook` enum
  like `InterceptorRevisionV1`: a run has one rulebook, so setting the
  rulebook's figure returns a crossing to it. A plain `Option<u64>` on the
  existing `ReviseCrossing` is the smallest surface.
- Letting the crossing force's controller set the capacity (as for
  `night`): the crossing side could then undo a host's 收船 cut the next
  instant with no trace. Letting a defender's controller lower it: one side
  would set the other side's lift. The host derives the lift, so only a
  trusted issuer sets it.
- A per-ferry memory in the engine (a cut or a sum keyed by site that a new
  crossing inherits): the engine has no ferry identity, and the host already
  holds the figures. The host revises each new crossing instead, and
  `wave_awaits_host` makes forgetting to do so fail safe.
- Treating a zero capacity as a refusal or as the crossing's end: the row
  asks for a passing slot, so a later revision can raise it again.

## Persistence and replay

- `SCHEMA_VERSION` 3 to 4 for every military record and the rulebook (the
  crossing record, the rulebook's intercept mode, and its crossing rules'
  `wave_awaits_host` changed shape). Because the rulebook gains a field,
  every rulebook's `rules_hash` moves, even with the flag off. Commands
  carry no schema number: a command JSON without `wave_men` is still
  admitted, and the field reads `None`.
- The plugin version, which feeds the plugin's semantic hash, is now
  `0.31.0` (was `0.24.0`), so the semantic hash of every resolver's plugin
  moves.
- A 0.30.0 save does not load on this build: its military payloads carry
  schema version 3 and its crossing records lack `intercept_sum_bp`, and its
  plugin semantic hash differs. There is no migration (same-version policy).
- The sum and the capacity live on the crossing record, so a snapshot, a
  continuation checkpoint, replay, and a fork carry them with the record.
  `RunningSum` uses no random stream, so it adds no draw evidence.
- Record validation refuses a crossing whose `intercept_sum_bp` is below
  5,000 or above twice `MAX_INTERCEPT_SUM_BP`, or whose `wave_men` exceeds
  `MAX_COMPONENT_MEN`.

## Known limits

- The sum is per crossing. A host that wants one sum per river, per ferry
  across a cancel and re-order, or per defending force keeps that figure
  itself and sets it on each crossing with a trusted `ReviseCrossing
  { intercept_sum_bp }`.
- A host cut or a carried sum holds on one crossing record only. Without
  `wave_awaits_host`, a crossing an actor orders anew lands the rulebook's
  figure, with its sum at 5,000, until the host revises it.
- A wave that is not judged (no eligible interceptor, no fight possible)
  does not move the sum, so the rounding holds over judged waves only.
- The plugin does not derive a capacity from hulls or boats: the host
  computes it and orders or revises it.
- The crossing report (`CrossingReportV1`) does not show the sum or the
  capacity; a host reads them from the crossing record.

## Acceptance mapping

All in `crates/extensions/canwu-military/tests/crossing_running_sum_and_wave_capacity.rs`:

| Acceptance | Test |
| --- | --- |
| 16 waves at 2,020 intercept exactly waves 3, 8, 13 | `sixteen_waves_at_2020_intercept_exactly_waves_3_8_and_13` (the pure sum function) |
| A wave at 10,000 is intercepted every time, a wave at 0 never | `a_wave_at_10000_is_always_intercepted_and_a_wave_at_0_never` |
| Waves at 5,020 alternate from the first | `waves_at_5020_alternate_from_the_first` |
| A save and continue in mid-crossing keeps the sum | `a_save_and_continue_in_mid_crossing_keeps_the_sum` (continuation checkpoint and snapshot, day 3 at 11,060, same checkpoint hash) |
| Two crossings in one boundary keep their own sums | `two_crossings_in_one_boundary_keep_their_own_sums` (day 1: 7,020 and 10,020) |
| Two crossings in one boundary with different `wave_men` carry each its own wave | `two_crossings_in_one_boundary_carry_each_its_own_wave_men` (300 / 700 / the rulebook's 1,000) |
| A revision mid-crossing changes the next wave; zero passes the slot; an unjudged wave leaves the sum | `a_host_revision_changes_the_next_wave_and_an_unjudged_wave_leaves_the_sum` |
| Only the host sets `wave_men`; a host cut stands | `after_a_host_cut_a_non_trusted_wave_men_revision_is_refused_and_the_cut_stands` |
| An interceptor present but no fight possible, or an ineligible interceptor, leaves the sum | `a_wave_with_an_interceptor_but_no_fight_possible_leaves_the_sum`, `a_wave_with_an_ineligible_interceptor_leaves_the_sum` |
| The host carries the sum across a cancel and re-order | `a_host_revise_carries_the_sum_across_a_cancel_and_re_order` |
| `wave_awaits_host` on: nothing lands until the host sets `wave_men` | `with_wave_awaits_host_a_crossing_lands_nothing_until_the_host_sets_its_wave` |
| `wave_awaits_host` off (and absent from JSON): the 0.30.0 behaviour | `with_wave_awaits_host_off_an_actor_crossing_lands_the_rulebook_wave` |
| Only the host sets `intercept_sum_bp` | `a_non_trusted_revise_of_intercept_sum_bp_is_refused` |
