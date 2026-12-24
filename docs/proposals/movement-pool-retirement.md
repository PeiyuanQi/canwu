# Movement Capacity Pools Retire After Their Window

Status: implemented in 0.35.0 (downstream gap G-149, engine finding E-42). It
changes `canwu-movement` only. Same version only: no compatibility with saves
of an earlier release. "Today" means 0.34.0.

## Problem

`MovementState::pools` only grows. `offer_pool` (`lifecycle.rs`) revises a
pool it finds and otherwise inserts one, and nothing removes one. At
`MovementLimitsV1::pools_per_runtime` (256) a new pool is a recorded
`limit_exceeded` rejection, whatever the 256 are: a pool whose window ended
years ago counts like one in use. From then on a run can only revise the
pools it has. Revising is a poor way out, because a pool keeps its resource,
its custodian, and its `consumed`, so each revision must offer everything ever
consumed on top of the new capacity.

Once a pool's window has ended, only these name it:

| Reference | When it goes |
| --- | --- |
| A binding in `MovementState::bookings` (its `pool`, and the allocation evidence in it) | When the booking closes: its leg arrives, fails, or is superseded, it is replaced, or the execution closes (G-83). Until then `validate` requires the pool. |
| `retired_consumption[pool]` | Never, today. `validate` requires the pool. It exists only to explain the pool's own `consumed`. |
| Operation outcomes | They store a hash of the input, not the pool. |
| Movement reports and observation heads | They show bookings, never pools. |

So a pool whose window ended, and that no binding names, can grant nothing
more and holds nothing.

## Options

1. **A retire command for the custodian.** Adds a public operation, and a
   custodian who has died or never sends it keeps the leak. E-50 rejected an
   operation that the other side must remember to send for the same reason. The
   custodian can already end a pool early: `OfferPool` with an earlier window
   end. Rejected.
2. **Evict the oldest ended pool when the 257th is offered.** No change below
   the bound, but whether a custodian can still revise an ended pool would
   depend on what other holders offered. Rejected.
3. **Retire it on its own, at a lifecycle settlement** (chosen). A closed
   execution already leaves this way (`retire_closed`), and an ended external
   participant leaves the live book without being asked (E-50).

E-50 moves the ended participant to the resource archive, because its
coordinator still owes an acknowledgement. Nobody owes a pool anything, and
this plugin has no archive, so a retired pool is simply removed. Versions of
the runtime record that held it stay in the record's history, as they do for a
closed booking.

## Decision

**When.** CM Design ruled that a pool whose window has passed and whose
bookings are all settled may retire. It goes at the first lifecycle settlement
more than `outcome_retention_minutes` (7 days) after `window_until`, if no
binding in `bookings` names it. Seven days is the time the runtime already
keeps a finished command's outcome. It lets the custodian read the final
counters or extend the window.

The 7 days run from the window's end, not from the last booking. When the last
booking closes after that time, the pool goes at the next settlement, possibly
at the same instant.

**Where in the boundary.** `retire_pools` runs once, before the boundary's
operations, so a pool whose last booking closes in a boundary leaves in the
next one. An offer always settles in the boundary after its command's own, so
it finds the room of every pool that was free by the end of that first
boundary. Running last instead would give an offer the same room.

**No wake.** Retirement schedules nothing. It happens in the next boundary
that admits any ingress. Until then the pool costs only its bytes.

**What leaves.** The pool and its `retired_consumption` entry.

**The identity is never used again** (CM Design's ruling), like an order's or
an execution's. It moves to `MovementState::retired_pools`. A pool identity
and revision, as allocation evidence cites them, therefore name one pool state
of the run, and a new pool starts at revision one as today.

**A late operation.**

| Operation on a retired pool | Result |
| --- | --- |
| `OfferPool`, from the old custodian or anyone else | Rejected, `conflict`. This is decided after the live pools and before the limit of 256, so it does not depend on room. An old offer sent again after its outcome was pruned gets the same answer. |
| `RequestBooking` | Rejected, `not_found`, and no booking is added. |
| `RevokeBooking` | Rejected, `not_found`. Today the custodian gets the same code, because the booking is gone. |

Today a late `RequestBooking` is admitted and the booking then fails:
`outside_pool_window` for a leg still to come, `window_elapsed` only when the
booking's own window has passed too. The failed booking makes its leg fail at
departure. With the rejection no booking is added, so the rejection does not
stop the leg from departing without that capacity. A lost booking that the
request was meant to replace, such as a revoked one, stays, and the leg then
fails with `capacity_unavailable`. A host must read the outcome.

**Using an identity up.** An offer under an unused identity whose window ended
more than 7 days ago is applied, and the pool retires at the next settlement.
So does a pool whose custodian moves the window's end that far back. Either
way the identity is spent.

## Persistence, hashes, and replay

- `MovementState` gains `retired_pools: BTreeSet<String>`, left out while
  empty. Until a pool retires, the record's bytes are unchanged.
- `validate` refuses a live pool whose identity is in the set, and a set entry
  that is not canonical (not empty, no surrounding white space). That is the
  rule a live pool's identity meets today. It bounds no length: an initial
  record may hold an identity longer than the 256 bytes an offer allows, and a
  stricter rule would fail every boundary once that pool retired.
- `MOVEMENT_SEMANTIC_HASH` changes to
  `7515760763bd6c01b93912c26e54ca418ef5fa0467dd9716d0ed462e8a287ba0`. The
  hashed line names 0.35.0. The report schema hash does not change.
- Retirement reads only the runtime record and the boundary's time, so a
  restored run, a continuation, and exact replay retire the same pools in the
  same boundary.

## Cost

One pass over at most 256 pools per lifecycle settlement, and one over the
kept bookings only when some pool's time has passed. Fewer pools also make
`allocate_pools` cheaper, since it scans the bookings once per pool.

The set never shrinks. It is part of the record that is cloned for every
operation and written whole at every change. Sizes assume about 33 bytes for
an identity with its JSON punctuation; none was measured:

| Rate | Identities in 100 years | Size |
| --- | --- | --- |
| The game's, as CM Design states it: about 26 a year | about 2,600 | some 90 KB |
| Heavy case: 20 pools a month | 24,000 | some 0.8 MB |

## Known limits

- 256 pools at once still holds, counting the 7 days. With 30-day windows a
  run can offer about 200 pools a month, though the set of retired identities
  then grows by as many.
- After a lapse, a standing pool needs a new identity. An extension that
  settles after the pool retired is a `conflict`.
- A pool with a far window end stays until its custodian brings the end
  forward. If the custodian has died, nobody can (a dead person issues no
  command), and it stays.
- A pool named by a lost booking stays until that booking is replaced, its leg
  fails or is superseded, or its execution closes.

## Tests

`crates/extensions/canwu-movement/tests/movement_pool_retirement.rs`:

- `a_pool_retires_after_its_window_unless_a_kept_booking_names_it`: the last
  minute of the retention and the minute after it; a pool that a leg under way
  still holds; a late booking; the retired identity refused to its old
  custodian and to another holder. A save before the first retirement, and a
  save and a continuation between the two, end with the same set. The run and
  its restored twins hold the same snapshot bytes, and exact replay agrees.
- `a_run_offers_more_pools_than_it_keeps_at_once`: four full sets, 1,024 pools
  in all. The boundary that admits a set's first commands retires the set
  before it. With 256 live, an unused identity is refused as `limit_exceeded`
  and a retired one as `conflict`. A twin restored half way holds the same
  bytes.
- `a_root_keeps_retired_identities_apart_from_live_ones`: a pool with an
  identity longer than an offer allows retires, and the run goes on; a root
  that holds a retired identity as a live pool, or one that is not canonical,
  is refused.
