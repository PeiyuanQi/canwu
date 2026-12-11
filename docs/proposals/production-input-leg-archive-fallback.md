# Production input leg: archive fallback at restore (0.31.0, e-prd-leg)

## Problem

Found by the G-140 design review (rev 2, D14): "`validate_resource_input_restore`
reads an input's allocation leg only from hot resource state and requires
`Consumed`. … once any ordinary archive commit archives the leg, restoring a
production root that still holds that input fails with 'production input
allocation leg is unavailable at restore'. No horizon is needed."

Confirmed by reading 0.30.0:

- `canwu-resource` `settle_consumption` (`runtime.rs` 4317-4319) marks the
  consumption a hot archive candidate and calls `mark_terminal_demand_closure`.
- `consume_leg` sets the reservation `Consumed` and the leg `Consumed`
  (`runtime.rs` 6256, 6259); `record_fulfillment` ends the demand when it is
  met (`runtime.rs` 6305-6311).
- `demand_closure_held` (`runtime.rs` 2138-2170) holds the closure back only
  for an active reservation, a `Reserved` leg, or a leg an open transfer draws
  on. None applies to a consumed input, so `mark_terminal_demand_closure`
  (`runtime.rs` 2172-2241) adds every leg of the closed demand as an archive
  candidate (2210).
- An archive commit takes candidates in sequence order (`prepare_resource_archive`,
  `archive.rs` 750-755) and removes the leg from hot state (`archive.rs` 1389-1390,
  `root.rs` 1437-1438). Nothing in production pins the leg.
- `validate_resource_input_restore` (`canwu-production` `query.rs` 546-549)
  then fails, although the consumption (557-587) and the outcome (605-656)
  beside it already fall back to `exact_resource_archive_record`.

## Contract

When the input's leg is not in hot resource state, restore reads it from the
resource archive through the head's lookup index (`exact_resource_archive_record`
with `ResourceTerminalRecordKeyV1::AllocationLeg`), requires the
`AllocationLeg` payload, and applies the same check as the hot path:
`ResourceAllocationLegVersionV1::from(&leg) == input.allocation_leg` and
`status == Consumed`. The hot path is unchanged. Without an archive provider a
missing leg is refused, as a missing consumption is.

Two effects on 0.30.0, both through `validate_resource_input_restore`, and
both only in host-called APIs (no plugin system calls them):

- **Live-run stall (no save or load).** A facility project whose input
  consumption or outcome has left hot state advances only with a continuation
  witness (`plugin.rs` 3360-3372). Otherwise every `AdvanceFacilityProject` is
  a recorded rejection. The host gets the witness from
  `enqueue_production_resource_continuation[_in_scope]`, which checks each
  input with `validate_production_resource_continuation`. Once an ordinary
  archive commit takes the input's consumption and leg (usually in the same
  sequence prefix), that check refuses with "production input allocation leg
  is unavailable at restore". The project can never advance again. The fix
  makes the witness obtainable.
- **Restore failure.** Every `validate_production_runtime*` call, so
  `from_production_snapshot_json*`, `from_production_checkpoint_journal*`,
  and `replay_production_from_journal*`, covers both execution inputs
  (`query.rs` 420) and project inputs (536). It also covers the re-check of
  each continuation witness's project (165). That re-check fails even for a
  witness obtained between two commits, because the witness stays valid
  in-boundary while the root no longer restores. Fork and `CompactedCanwu`
  continuation-checkpoint restore do not run production's restore validator. A
  host that checks a continued run with
  `validate_production_resource_continuation` was affected.

Release-note line (CM adoption): "canwu-production: a held input's consumed
allocation leg is read from the resource archive once an archive commit takes
it. On 0.30.0, a facility project that outlived its input's archive commit
could not get a continuation witness and never advanced, and a root that held
such an input did not restore."

## Alternatives rejected

- Hold a demand's closure while a production root holds one of its legs: it
  needs a cross-plugin read in the resource archive rule and keeps hot state
  growing with every held input.
- Drop the leg check at restore: the leg version and `Consumed` status are the
  binding's evidence; the archive record carries them exactly.

## Persistence and replay

No persisted shape, format number, or hash domain changes. The check runs
outside every boundary (host-side restore wrappers and the host-side pre-check
before the witness ingress); no boundary reads it, so replay digests are
unchanged. No plugin semantic hash moves. `docs/versioning.md` records reads
outside every boundary as moving no semantic hash, and this change is not
named in G-138's 0.31.0 production hash line. A 0.30.0 save is not read
(same-version policy).

## Known limits

- The in-boundary admission reads (`plugin.rs` 3270-3293, 3591-3633) still
  read the leg from hot state only. They cannot be reached while the leg is
  archived: archive commits are the canonical sequence prefix
  (`enqueue_resource_archive` re-prepares and refuses any other batch), a
  consumption is enlisted before its leg, and both reads run only after a hot
  consumption is found. If one were reached, its refusal would be a recorded
  rejection, never a failed boundary. No E-row.

## Acceptance

`a_held_input_whose_consumed_leg_was_archived_restores_from_the_resource_archive`
(`canwu-production/tests/g3_contract.rs`): a facility project holds a consumed
input; its leg is enlisted as a closed demand's archive candidate; an ordinary
`prepare_resource_archive` / `enqueue_resource_archive` commit takes it; then
snapshot, checkpoint journal, replay, continuation checkpoint (with
`validate_production_resource_continuation`), and continuation witness restores
succeed; an archived leg of another revision, and an archived leg `Released`
instead of `Consumed`, are refused with "differs from its exact resource
binding". On 0.30.0 the restore before the commit passes. The first restore
after the commit (the snapshot restore) fails with "production input
allocation leg is unavailable at restore".
