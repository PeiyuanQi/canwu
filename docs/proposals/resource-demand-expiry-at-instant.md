# Resource Demand Expiry at Its Instant

Status: built for 0.31.0 (package G-122), fix passes 1 to 4 applied. Tests
written, not yet run.

## Problem

Downstream row G-122 (CM, filed 2026-11-27):

> A demand's `expires` takes effect only when an allocation pass runs, so a
> demand past its instant still reads open until the next pass.
>
> **Contract:** a demand's expiry takes effect at its `expires` instant
> whether or not an allocation pass runs: either an expiry sweep the host
> calls at each boundary, or `expire_demands` exposed for a host to call; the
> demand reads `Expired` with its filled part kept. **Acceptance (Canwu
> test):** a demand past `expires` with no allocation pass reads `Expired` at
> the next boundary, its filled quantity unchanged.

In 0.30.0 only `ResourceState::allocate` called the private `expire_demands`.
Every host that read a demand's state had to repeat the rule
`now >= expires_at` itself. CM does this for now, as `now > expires`; Canwu
expires a demand when `now >= expires_at`, at the instant itself.

## Contract

The resource plugin expires demands itself. The host makes one call when
the run is created and after each load (item 4); nothing else.

1. **The sweep.** The lifecycle system (`settle-resource-lifecycle-v1`)
   sweeps the demands whose `expires_at` is at or before the boundary's
   time, in every boundary it runs in. It sweeps once after archive
   maintenance and before the first other resource packet, and once after
   the packets. A sweep has two phases. It first chooses the due demands
   it expires, in expiry order and then by identity, sizing each from the
   live root against the free room without attaching or changing anything
   (`ResourceState::select_demands_to_expire`, item 5). It then attaches
   the closures of the chosen demands only, copies the root once, and
   expires them (`ResourceState::expire_selected_demands`).
   - When the sweep has room for every due demand, no operation in the
     boundary reads a demand past its instant as open: an amendment,
     cancellation, consumption, transfer start, or batch item on the demand
     or its legs finds it `Expired` and is refused as on any expired demand.
     A completion lease certified on such a leg keeps its reserved slots
     until the host releases it.
   - When it does not (item 5), or more are due than the budget, the demands
     it did not expire are still open while the boundary's operations
     settle, and an operation on them settles as before 0.31.0.
   - The sweep after the packets takes the demands past the first sweep's
     budget, demands a packet submitted or amended to an instant already
     past, and demands a packet made room for.
2. **The same expiry as an allocation pass.** Both paths run one body,
   `ResourceState::expire_demand`. The demand reads `Expired`, its
   `fulfilled` is kept, and its revision moves by one. Its active reservations
   and their legs read `Expired`, and what they held returns to the accounts
   and to the access grant. The demand leaves the due, expiry, and dirty
   indexes, and its closure becomes hot terminal, unless an open transfer
   still draws on it. The demand records no expiry time, so no instant is
   stamped, on either path. Like any applied operation, the sweep dirties
   every report grant. It records no outcome, because it has no operation
   key. It emits `canwu.resource.operation_settled.v1`, which names the
   requesters of the expired demands.
3. **The wakes.** The lifecycle is event-driven, so it does not run in a
   boundary that admits nothing. The public ingress
   `resource_demand_expiry_wake_v1` (`RESOURCE_DEMAND_EXPIRY_WAKE_INGRESS`)
   fixes this. After each boundary whose expiry state changed (a wake was
   admitted, a sweep expired something or ran out of budget, or the earliest
   expiry instant after the boundary moved), the lifecycle keeps these wakes
   of its own pending, and only these:
   - one at the earliest expiry instant after the boundary;
   - when a sweep's budget ran out while a due demand it could expire now
     was left, one in the next boundary at this instant (no delay). When
     the budget and the free room run out together, no such wake is queued:
     it would find no room.

   The sweep schedules no timed wake of any kind: not for an archive
   backlog, not for room leases reserve, not for the byte cap (item 5). It
   lists its own pending wakes once
   (`SimulationView::cancellable_plugin_ingress`), keeps one at each instant
   it needs, schedules the missing ones, and withdraws every other one with
   `BoundaryDirective::CancelPluginIngress`. So a demand filled, cancelled,
   amended, or rejected while it held the earliest instant leaves no wake
   behind, and a head that moves back and forth leaves one wake. Every
   write that takes a demand out of the expiry index drops a key it leaves
   empty (`unindex_demand`), so the head of the index is always an instant
   some open demand expires at; the readers of the encoded index also skip
   a key with no demand. The wake settles nothing itself.
4. **The opening scenario and loads.** No settlement has moved the instant
   of a demand the scenario installed, so nothing wakes it. The host calls
   `enqueue_resource_demand_expiry_wake(run)` once after the run is created
   and after every load. It reads the encoded expiry index, the pending
   ingress, and the run's evidence counts, and:
   - when the earliest instant is ahead of the run's time, queues one wake
     there unless one is pending there;
   - when a demand is already past its instant, queues one wake at the run's
     time, but only on a run that has settled no boundary and has no expiry
     wake pending.

   On a run that followed this contract, every demand past its instant was
   swept in a boundary at or after that instant, and is open only for want
   of room. So after a load of a checkpoint, snapshot, or fork of such a run
   the call queues nothing, including for a demand left open in an archive
   backlog, and the loaded run settles as the run it came from. A fresh run
   with an overdue opening demand gets one wake at its time. A host that
   rebuilt a run without its pending ingress gets the wake at an instant
   ahead, but not one for a demand already past its instant: that demand
   expires at the first boundary the lifecycle runs in, as does an opening
   demand of a run that never made the call. A host-queued wake is not the
   plugin's to withdraw: if the earliest instant moves before it, it stays
   as one orphan boundary.
5. **Room.** The sweep is ordinary work: its closures must fit beside the
   hot terminal records and the room admitted local leases reserve, and the
   hot outcomes beside the outcome slots they reserve, as for an applied
   operation.
   - The free room is read from the root's ledgers and its admitted leases.
   - Each due demand is sized from the live root, which holds an open
     demand, its reservations, its legs, and the open transfers: one record
     for the demand and two per reservation, or none when an open transfer
     or a reserved leg holds the closure. No closure record of an open
     demand is ever hot (debug builds assert it).
   - A closure that adds no record is chosen whatever the room, as an
     allocation pass would expire it.
   - A closure that fits the room left is chosen and spends that room.
   - A closure larger than the room left is a misfit: not chosen, and the
     selection goes on, so a large closure never holds back smaller ones
     behind it. It expires once a write frees room for it.
   - A closure that could never fit, even beside an empty backlog and no
     reservation (`ReservedCapacity { permanent: true }`), is passed over
     and counts against neither cap, so any number of them cannot hide the
     demands behind them.
   - The selection chooses at most `max_allocation_candidates` demands.
     Once that budget is spent it walks on, past misfits and demands that
     can never fit, only to learn whether a demand it could expire now is
     left; if one is, it asks for a wake in the next boundary at this
     instant (item 3). It stops at as many misfits as the budget, which
     bounds the work of a sweep while room is short.
   - The copy is taken after every attach. When the kept expiries pass the
     operation byte cap, the sweep keeps half of them, then half of those,
     and so on, each time from that copy; with none kept the root is as it
     was and the shortage is `root_limit`. The boundary always settles.
   - Demands left due for want of room get no wake. Archive room and lease
     reservations are freed only by a resource write (an archive commit, a
     lease completion or release, a settlement), and the boundary that
     admits that write sweeps after it. Bytes the reports system frees,
     later in a boundary, are used by the next boundary the lifecycle runs
     in.
   - Every boundary whose sweep leaves demands due for want of room emits
     one `canwu.resource.demand_expiry_deferred.v1`
     (`RESOURCE_DEMAND_EXPIRY_DEFERRED_EVENT`, read back with
     `ResourceDemandExpiryDeferredV1::from_event`): the boundary's time, how
     many demands are still due, the shortage code (`archive_backlog`,
     `reserved_capacity`, or `root_limit`), and the sweep budget. It names no
     packet and no entity, and it is emitted in a boundary whose lifecycle
     ran for events alone too. `canwu.resource.ingress_skipped.v1` keeps its
     rule: one event per admitted packet that settled nothing.
6. **Cost.** Stated after fix pass 3:
   - A boundary with no resource packet other than a wake (a report wake also
     counts as no packet) and nothing due reads the keys of the live record's
     encoded `demand_expiry_index`, and does not decode the root. The keys are
     minutes as text in text order, so the check stops at the first due key
     and otherwise parses every key: one per distinct expiry instant of the
     open demands, at most `max_demands` (8,192 canonical), tens of
     microseconds. It runs in every event-bearing boundary of the run. In
     0.30.0 such a boundary read nothing at all; this read is the one new
     cost there.
   - While demands stay due, every event-bearing boundary decodes the live
     root, because the encoded check finds them due, and each sweep walks the
     due demands in order, sizing each from the live root (a few map reads
     per reservation). It chooses at most `max_allocation_candidates`
     demands and stops at as many misfits (or at the first demand it could
     expire now once the budget is spent); demands that can never fit are
     sized too but count against neither cap.
   - Only the chosen demands are attached: the demand, its reservations and
     legs, and the accounts and access grant they name
     (`ResourceRootWork::attach` on the demand key). Never every account,
     whatever the source policy, and never a demand that does not fit.
   - A sweep that chooses something copies the attached state once, and
     expires again from that copy for each byte-cap halving.
   - Reconciling the wakes reads the run's pending ingress once, and only in
     a boundary whose expiry state changed.
   - Each wake instant that is not already a boundary of the host's stepping
     costs one more kernel boundary (see Known limits).

## Alternatives rejected

- **Expose `expire_demands` for the host to call** (the row's second
  reading). This needs a new public operation, an operation key, and an
  outcome per call. Every host would have to remember to call it. The sweep
  meets the row's first reading with no new operation.
- **A boundary system on a fixed cadence.** The cadence would be chosen by
  the host, so a run without that cadence would never expire demands. It
  would also change the cadence contract of a plugin whose systems are all
  event-driven.
- **A wake per submitted demand, or per distinct instant.** This sends more
  packets and covers no more cases than one wake at the earliest instant.
- **A persisted "wake scheduled at" field.** This would move the live-root
  format to cover the opening scenario, which the host helper covers with
  one call.
- **Sweeping only after the packets.** An operation in the same boundary
  would then read a demand past its instant as open. That is what the row
  calls wrong.
- **An all-or-nothing batch (the first build).** A batch whose closures
  could never fit together was retried the same way forever (review R1).
- **Timed retries for want of room (fix pass 1).** Retries at one, two,
  four … minutes fell off a host's day grid, so each was an extra boundary
  that advanced boundary-counted deadlines and that raw steppers had to
  settle (review R12). Only a resource write frees room or bytes, and that
  write's boundary sweeps anyway, so a retry could never find more room
  than the write's own boundary does.
- **Stopping at the first closure that does not fit (fix pass 1).** A large
  closure at the head held back every smaller one behind it (review R10).
- **Expiring while attaching (fix pass 2).** The copy was taken at the
  first expiry, before later closures were attached, so a byte-cap
  take-back left the work naming records the root no longer held and
  failed the boundary (review R17).
- **Tracing the sweep with `ingress_skipped.v1` (fix pass 2).** That event
  names a packet that settled nothing, which its sender sends again; the
  sweep's trace named a wake or a packet that had settled (review R22).

## Persistence and replay

- No persisted shape changes, and no format number moves: not the live root,
  the buckets, the snapshot, the checkpoint or journal, or the continuation.
  The wake's payload is `{"format_version": 1}`.
- `RESOURCE_SEMANTIC_HASH` moves, from `b80ec39c…de` to
  `84422a1c74a3ea1af941bc314c3c5ea4b66f6ab28caf6c551e6f6ed282740be1`. That is
  the BLAKE3 of `canwu-resource plugin semantic hash 0.31.0: a demand expires
  at its instant without an allocation pass, the lifecycle sweeps expired
  demands before and after the operations of each boundary it runs in,
  chooses and sizes the due demands from the live root first and expires
  those that fit the free room in expiry order, passing over the rest,
  copies the root once after every attach, schedules no timed retry for want
  of room, emits a demand expiry deferral event in each boundary that leaves
  demands due, and keeps one wake at the earliest expiry instant after the
  boundary, withdrawing superseded wakes` (one line, one space after each
  comma and colon). The descriptor also gains the ingress
  `resource_demand_expiry_wake_v1`, the lifecycle's target for it, and the
  event `canwu.resource.demand_expiry_deferred.v1` in the lifecycle's
  `emits`. The plugin version is `CARGO_PKG_VERSION`, so it moves with the
  release. G-125 also moves the hash (G-139 does not), so the integrator
  writes one 0.31.0 line that names both packages and recomputes it.
  (Integration: the value above is this package's alone and is superseded.
  The released constant is the combined 0.31.0 hash
  `d4e29955e8b7dc765986c0fbf8f020d562f2d7a3f1c197f2827a6b1cb9d89b9b`. Its
  line is the one above with `, walking past the budget only to find a
  demand it can expire now` after `passing over the rest`, followed by
  G-125's batch-lease clauses; the 0.31.0 entry of `docs/versioning.md`
  gives it in full.)
- Restoring a 0.30.0 save fails, because the plugin semantic hash differs.
  This build has no migration (same-version policy).
- A wake and its cancellation are ordinary plugin ingress a boundary
  generates. The journal records them, a continuation checkpoint carries a
  pending wake, and a replay regenerates both. The sweep reads only the root
  and the boundary's time, so the same inputs give the same digests, and a
  fork and a restore agree.

## Known limits

- **A demand can read `Open` past its instant while room is short.** A
  demand whose closure does not fit the free room stays open until the
  boundary of the resource write that frees room; one whose closure can
  never fit (more than 127 reservations at the canonical 256-candidate room)
  stays open for good, by the sweep or by an allocation pass, as in 0.30.0.
  Operations in between settle on it as on any open demand. CM keeps its own
  `expires_at <= now` guard for these cases.
- **Progress is bounded in archive commits, not boundaries.** With
  everything else idle, the demands due at one instant all expire within
  ⌈(Σ closure − free₀) / (room − 1 − reserved)⌉ archive commits, plus
  packing loss, where free₀ is the room free at the instant, room is
  `max_archive_candidates`, one slot holds the commit's receipt, and
  reserved is the room admitted local leases hold. A batch lease (G-125)
  holds only what its unsettled members and its `Release` may still write,
  so while its carts travel it keeps their remaining records, not the whole
  batch (integration fix X1). Expiry resumes in the boundary of each commit,
  not on a timer.
- **Hosts must visit wake instants.** Each instant that ever becomes the
  earliest expiry instant after a boundary is a pending wake. The sweep adds
  no instant of its own: a same-instant wake when the budget runs out is at
  an instant already being settled, and room shortage adds none.
  - CM snaps every demand expiry to its day grid, so its wakes fall on
    boundaries CM settles anyway and cost no extra boundary.
  - A stepper whose day boundaries are calendar ingress
    (`advance_canonical`, `step_canonical`) merges a wake on its lattice into
    that boundary. A wake off the lattice is one extra kernel boundary. When
    more than twice the budget is due at once, each further same-instant wake
    adds one boundary at that instant.
  - A host that calls `advance_canonical(d)` and then settles its own cadence
    boundary at the target gets one more boundary at that instant whenever a
    wake falls there.
  - A host stepping with raw `settle_boundary` must settle a boundary at each
    wake instant: the kernel refuses one that steps past pending ingress
    (`InvalidBoundary`). Withdrawn wakes no longer cause this; the
    host-queued opening wake still can when the head moved before it.
  - Each extra boundary is event-bearing, so every event-driven system of
    every plugin runs, and boundary-counted deadlines advance: completion
    grants' `expires_after_boundary`, the 8-boundary preactivation lease TTL,
    and a partition's `guaranteed_max_wait_boundaries`. A boundary that
    expires something moves the root revision, so an `Allocate` queued
    earlier with the revision then current is refused as stale.
- **Cost while due.** While demands stay due for want of room, every
  event-bearing boundary decodes the live root and walks the due demands up
  to the caps (item 6). Demands after `max_allocation_candidates` misfits are
  not examined in that sweep, so one that would fit waits behind them until
  a write frees room.
- **A demand that can never fit costs something in every boundary.** Its
  closure is larger than the whole room (more than 127 reservations at the
  canonical 256-candidate room), so it stays due until it is cancelled.
  Until then every event-bearing boundary of the run decodes the live root,
  sizes it in each of the two sweeps (a few map reads per reservation), and
  emits one `demand_expiry_deferred` event
  (`reserved_capacity`). The remedy is the host's: cancel the demand. CM's
  adapter caps a demand at 64 reservations, so CM stays below this at the
  canonical room.
- **An allocation pass whose `at` is before its boundary's time** finds the
  demands that expired between `at` and the boundary already expired. The
  sweep runs at the boundary's time.
- **Different room rules on the two paths.** An allocation-pass expiry still
  measures its closure against the archive-candidate budget alone (the
  0.30.0 rule), and a closure that does not fit rejects the pass. The sweep
  sizes against the free room, which also keeps lease reservations free.
  The records each path writes are the same.
- **A sweep-only boundary does not retire finished leases**; the next
  operation does, as before.

## Acceptance mapping

| Row / brief / review item | Code | Test |
| --- | --- | --- |
| Expiry at `expires` without an allocation pass; filled quantity unchanged (CM test a) | `plugin.rs` `sweep_expired_demands`, `settle_lifecycle_on`; `runtime.rs` `select_demands_to_expire`, `expire_selected_demands`, `expire_demand` | `gap_g122…`: `a_partly_filled_demand_reads_expired_at_its_instant_without_an_allocation_pass` (`fulfilled == 40`, equal to a detached `Allocate` at the instant) |
| Through the self-wake, in a boundary that admits nothing else (CM test b) | `enqueue_resource_demand_expiry_wake`, `wake_demand_expiry` | the same test: the boundary at the instant admits only the wake; `a_moved_earliest_expiry_instant_leaves_one_wake`: wakes the plugin scheduled itself expire `middle` and `partial` |
| A consumption at the instant finds the demand `Expired` (CM test c; review R7 ordering) | first sweep before the packets | `typed_consumption_provider.rs`: `a_consumption_at_the_demand_expiry_instant_finds_the_demand_expired`, with its control: the same packet against a demand expiring a minute later applies (R15) |
| 300 demands at one instant; none retried forever (CM, R1, R12) | sizing against the free room; no timed wake | `three_hundred_demands_at_one_instant_expire_by_the_archive_commit_that_makes_room` (canonical limits: 256 at the instant, none in a later sweep without room, 44 in the archive commit's boundary; no wake left at any point) |
| Demands left due are traced in each sweeping boundary, by their own event (R2, R12, R22) | `RESOURCE_DEMAND_EXPIRY_DEFERRED_EVENT` in `wake_demand_expiry` | the same test: one `archive_backlog` deferral with 44 due at 60, at 61 (a boundary with only another plugin's tick, no resource packet), and at 62 (a host wake), and no `ingress_skipped` event at any point |
| Never-fitting closures do not use the budget (R10, R18) | `select_demands_to_expire`, `passed_over` | `a_closure_that_never_fits_does_not_hold_back_the_demands_behind_it` (room 9 with 2 setup outcomes, budget 4, a 9-record head, 7 one-record demands behind it all expire; head open; `reserved_capacity` deferral; no wake) |
| A closure larger than the room left does not hold back smaller ones, and expires once room frees (R10, R19) | misfit branch of `select_demands_to_expire` | `a_closure_larger_than_the_free_room_waits_without_holding_back_smaller_ones` (room 8 with 2 setup outcomes; the 7-record head sorts first, which the fixture asserts; the 4 one-record demands behind it expire; `archive_backlog` deferral; the head expires in the archive commit's boundary) |
| A byte-cap take-back never fails the boundary, and a partial keep persists (R17, R26) | select, attach, copy once, expire, halve from the copy | `a_sweep_past_the_byte_cap_keeps_the_expiries_that_fit` (six allocated demands on six accounts; the operation share of the cap two thirds of the way from the encoded pre-sweep root to the encoded all-expired root; 1 to 5 expiries persisted with their reservations expired, the rest open; one `root_limit` deferral counting the rest) |
| A held closure expires while the room is full (R20, R25) | records 0 chosen whatever the room | `a_demand_whose_closure_an_open_transfer_holds_expires_while_the_room_is_full` (a transfer open on the right leg, the left leg still active: the demand expires with the room full, its left reservation and leg expire, the transfer stays open; a one-record demand waits with one deferral) |
| Budget runs out (MoreDue) | zero-delay wake | `demands_past_the_sweep_budget_expire_in_the_next_boundary_at_the_instant` |
| Opening-scenario demands, and loads (R3, R13, R23) | `enqueue_resource_demand_expiry_wake` | the main test (idempotent call; restored run keeps the wake); the 300 test (a run restored mid-backlog, and the run itself, get `None`); `a_fresh_run_with_an_overdue_opening_demand_gets_one_wake_at_its_time`; `an_opening_demand_without_a_wake_expires_at_the_next_lifecycle_boundary` |
| Superseded wakes withdrawn; no empty index key (R4, R11) | `CancelPluginIngress` in `wake_demand_expiry`; `unindex_demand` | `a_moved_earliest_expiry_instant_leaves_one_wake` (a cancellation and an amendment move the wake, no key left at 120 or 300) |
| Pooled demand expiry does not read every account (R5) | `work.attach` on the chosen demands' keys | the consumption test's demand is pooled; debug builds compare with the whole root |
| A boundary before the instant changes nothing (R16) | `settle_resource_lifecycle` early return | the tick at minute 599 with the 600 wake pending: no record changed, wakes still `[600]`; this checks no regression only, not the cost |
| Save, restore, fork, replay | wakes are pending ingress | the main test |
