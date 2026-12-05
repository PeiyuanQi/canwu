# A Movement Whose First Leg Starts Mid-Connection

Status: implemented on branch `fix/g133` for the 0.29.0 candidate. It is
uncommitted and untested: the tests are written and compile, and the
orchestrator runs them. It answers downstream gap G-133 under these rulings
from the downstream's design lead:

- the contract (2026-12-05);
- the review fix round, which ruled that a hold under way freezes the leg
  (S3 (a)) and that a reroute stays two steps (reroute (a)).

## The gap

Before this change, every route leg ran node to node. A traveller who had to
leave from a point part-way along a connection could only be planned from one
of the connection's nodes, so from departure every reader placed it at that
node:

- `canwu-transport` set `current_endpoint` to the plan's origin;
- the movement report's `origin` and `last_known_endpoint` named that node;
- a reroute before any failure restarted there.

`DelayLeg` could only make a leg later; nothing could make one shorter.

## The contract

1. **Start point.** A plan's first leg may start `start_bp` basis points along
   its own connection, counted from the connection's `from` node.
   `CONNECTION_BASIS_POINTS` (10,000) is its `to` node. Only the first leg may
   carry a start point.
2. **One proration, in the engine.** The first leg's minutes are
   `ceil(full × (10,000 − start_bp) / 10,000)`. `full` is the connection's
   whole traversal at the leg's departure, after any edge condition has
   adjusted it.
   - The arithmetic uses exact integers in `u128`, so it cannot overflow for
     any `SimDuration`.
   - The host plans with full minutes. The planner prorates once and records
     the start point on the leg, and every later leg follows from that leg's
     arrival.
   - Nothing downstream prorates again: the movement plugin times a leg by its
     planned duration, as before.
3. **The ends.** A `start_bp` of 0 is an ordinary leg and is omitted from JSON.
   A request start of 0 is exactly no start (see
   [Start at 0](#start-at-0)). A `start_bp` of 10,000 is an empty leg, and
   above 10,000 lies beyond the connection. Each of these is refused with its
   own typed reason, and so is a start point on a later leg.
4. **At the point from admission.** From the moment the itinerary is installed
   (and so from departure), these read the point on the connection:
   - the execution's endpoint;
   - the report's `origin` and `last_known_endpoint`;
   - the leg observation's `from`.

   No reader sees the traveller at either node before the leg arrives.
5. **Reroute and `DelayLeg` act at the present point** (see
   [Present point](#present-point)).
   - A reroute that leaves mid-connection carries the point as its first
     leg's `start_bp`, or 10,000 minus it on the reversed connection.
   - A leg under way is rerouted in two steps at the same instant: `FailLeg`,
     then the `Reroute`. No instant is spent at a node.
   - A `DelayLeg` under way freezes the traveller at its present point until
     the hold ends (see [Holds under way](#holds-under-way)).
6. **Typed places.** `origin` and `last_known_endpoint` are a `RoutePlace`:
   `Node(id)` or `OnConnection { connection, bp }`, with `bp` in the
   connection's own frame. `origin` keeps the point for the movement's life;
   `last_known_endpoint` becomes a node at the first node reached.
7. **Transport endpoint.** `TransportExecution::current_endpoint` is an
   `Option<RoutePlace>`, so it can say "on connection C at B".

## API and record changes

### `canwu-routing`

- **`RoutingRequest::start: Option<RouteStart>`**, with
  `#[serde(default, skip_serializing_if = "Option::is_none")]`.
  - `RouteStart { connection, start_bp }` uses `deny_unknown_fields`.
  - `RoutingRequest::effective_start()` is `start`, except that a `start_bp`
    of 0 reads as `None`.
  - The connection must leave the request's `origin`. The search seeds one
    label at the connection's `to` node at the prorated arrival, instead of a
    label at `origin`. Both algorithms (`FifoDijkstraV1`,
    `BoundedLabelCorrectingV1`) and a compiled `RoutingIndex` plan alike,
    edge conditions included.
- **`RouteLeg::start_bp: u32`**, the last field, with
  `#[serde(default, skip_serializing_if = "is_zero_bp")]`, plus
  `RouteLeg::start_place()`.
- **`RoutePlace`**, `#[serde(untagged)]`, with `node()` and `on_connection()`:
  - `Node(RoutingNodeRef)` encodes as the bare id string, exactly as a
    `RoutingNodeRef` field did;
  - `OnConnection(ConnectionPoint)` encodes as `{"connection": .., "bp": ..}`.

  `ConnectionPoint { connection, bp }` uses `deny_unknown_fields`, so an
  object with any other field reads as neither arm and is refused.
- **Helpers:** `CONNECTION_BASIS_POINTS`, `LegStartRefusal { EmptyLeg,
  OutOfRange, NotFirstLeg }`, `check_start_bp`, `check_leg_starts`,
  `prorated_leg_duration`, `point_on_leg`.
- **Errors:**
  - `RoutingError::StartRefused(LegStartRefusal)` for a refused `start_bp`;
  - `RoutingError::InvalidStart(InvalidRouteStart)`, where `InvalidRouteStart`
    is `UnknownConnection(id)` or `NotFromOrigin(id)`.
- All of these are re-exported from `canwu-api`.

### `canwu-transport`

- **`current_endpoint: Option<RoutePlace>`** (was `Option<String>`):
  - installation sets it to the first leg's `start_place()`;
  - a reroute whose first leg starts mid-connection sets it to that point;
  - a reroute whose first leg leaves a node sets it to that node when the
    execution has stood on a connection (the endpoint is a point, or an
    earlier revision's first leg started mid-connection), and otherwise
    leaves it as it was (as before);
  - completing a leg or settling an arrival sets `Node(to)`.
- **Typed refusals:** `install_initial_itinerary` and `reroute` refuse with
  `TransportError::LegStart(LegStartRefusal)`, and `MovementOrder::validate`
  with `MovementOrderError::LegStart(LegStartRefusal)`.
- **`TRANSPORT_SEMANTIC_VERSION`** moves from `canwu-transport.v6` to
  `canwu-transport.v7`.

### `canwu-movement`

- **New `MovementErrorCode`s**, each a recorded `Rejected` outcome of the
  operation key (the command is accepted and the boundary settles):
  - `StartPointEmptyLeg`, `StartPointOutOfRange`, `StartPointNotFirstLeg`, from
    `LegStartRefusal`;
  - `StartPointMismatch`, for a reroute that does not leave from where the
    movement stands mid-connection.

  On the wire they are `start_point_empty_leg`, `start_point_out_of_range`,
  `start_point_not_first_leg` and `start_point_mismatch`.
- **Report places:** `MovementReportV1::origin` and `::last_known_endpoint`,
  and `MovementLegObservationV1::from`, are `RoutePlace`.
  - A movement that has never stood on a connection keeps the node-only
    reading of `last_known_endpoint`.
  - Once one has, the place where the latest visible revision starts replaces
    the last arrival when that revision was installed later. That place is a
    point, or the node a later reroute leaves from.
- **`MovementState::present_place(execution, at) -> Result<RoutePlace,
  MovementError>`.**
- **`MovementLegHoldV1`** gains `frozen_bp: Option<u32>` and
  `remaining: Option<SimDuration>`, both omitted when `None`. It also gains
  `held_due()`, which is `until` plus `remaining`. `extension()` now measures
  from `held_due()`.
- **`MovementOrderRecordV1::stopped_bp: Option<u32>`**, omitted when `None`:
  the point a leg stopped at when it failed while a hold under way froze it.
- **Restore checks.** The runtime validator checks these, and restore runs
  it. Each failure is a `MovementErrorCode::InvalidState` error, so restore
  reports `InvalidDomainRecord`:
  - every persisted revision's start points;
  - an `OnConnection` endpoint: strictly between the nodes, equal to the active
    revision's first-leg start place, and only before that leg arrives;
  - a hold's frozen point and remaining minutes: both present or both absent,
    and the point equal to `point_on_leg` after `planned − remaining` minutes;
  - a stopped point: on a failed leg under way, between its `start_bp` and
    10,000.

### First-party readers

- `canwu-correspondence` reroutes a carrier from its execution's endpoint
  node. Its requests never set a start, so the endpoint is always a node. An
  `OnConnection` endpoint is reported as an invalid record rather than
  misread as a node.
- No other crate, example, or reference integration reads the report or the
  endpoint, `canwu-military` included.
- Struct literals of `RoutingRequest` and `RouteLeg` in tests,
  `examples/routing_scale.rs` and `canwu-economy-reference` gain
  `start: None` / `start_bp: 0`.

## Start at 0

A `RouteStart` whose `start_bp` is 0 is no start:

- `plan_route`, `RoutingIndex::plan_route` and both cache keys normalize it
  to `None`;
- the named connection is neither pinned nor checked, even if it is unknown
  or does not leave the origin;
- the plan, its digest and the cache key equal those of a request without
  `start`.

## Rounding rules

- **Leg minutes:** `ceil(full × (10,000 − start_bp) / 10,000)`, applied once,
  in the planner (`prorated_leg_duration`). A part-minute rounds up.
  - Under an edge condition, the per-mille adjustment rounds up first and the
    proration rounds up after it. This can be one minute above a single exact
    rounding.
- **Point after walked minutes** (`point_on_leg`):
  `start_bp + floor((10,000 − start_bp) × walked / D)`, with `walked` clamped
  to `0..=D`. `D` is the leg's planned duration: planned arrival minus planned
  departure, which is the prorated minutes. Progress floors, so the point is
  never ahead of the traveller.
- **Reversed frame:** a point `p` on a connection is `10,000 − p` on the
  connection whose `from` and `to` are swapped.

## Holds under way

A `DelayLeg` hold of a departed leg, set at `h` with `until` `u`, works like
this:

- **Freeze:** the leg stops at its present point from `h` until `u`.
- **Walk on:** from `u` it walks the planned minutes it had left. It arrives at
  `u + (D − walked before the hold)` and is never re-prorated from the point.
- **Stored values:** the frozen point (`frozen_bp`) and the minutes left
  (`remaining`) are stored on the hold.
- **Allowed ends:** `u` may be any time from `h`, so a hold may end before the
  scheduled arrival.
- **Retiming:** `extension()` (`held_due() − scheduled_at`) is the arrival's
  delay, which `retime_later_legs` adds to `schedule_shift` and to the later
  legs' booking windows.

Further holds follow from those values:

- **A later hold while frozen** (`h2 < u`) keeps the frozen point and the
  minutes left.
- **A later hold after `u`** freezes the leg where its walk has reached: the
  minutes walked are `D − remaining + (h2 − u)`.
- **A hold once the leg has reached its node** (walked = D) is frozen at
  10,000. It holds the leg at the node, which `present_place` reads as
  `Node(to)`, never 9,999. The leg arrives at `u`. Such a hold must settle in
  the boundary of the arrival, before it. An operation acts before a due
  packet admitted in the same boundary, but a command's operation settles in
  the boundary after the command's own: a command sent for the arrival's
  instant acts after the leg has arrived and is rejected. An incident queued
  for that instant acts before the arrival.
- **A failure while a hold under way froze the leg** stores the point it
  stopped at on the order (`stopped_bp`). The hold itself ends with the
  failure.
- **A departure hold is unchanged:** it ends no earlier than the departure
  first held, and it stores neither field, so its bytes are as before.

This applies to every leg under way, not only legs with a `start_bp`. Under
0.28.0, a hold under way moved the arrival to `until`: the leg walked at the
planned pace and waited at the end. A hold could not end before the scheduled
arrival. Now a hold delays the arrival by the minutes held.

## Present point

`MovementState::present_place` says where a movement stands, at a time no
earlier than the latest operation on it:

- **Until its current leg departs:** the execution's endpoint. That is the
  start point, the last node reached, or a reroute's start place.
- **While its current leg is under way:** the point after the minutes walked,
  held at 9,999 until arrival.
  - During a hold under way, it is the frozen point, or the node for a hold at
    the node.
  - After a hold has ended, the minutes walked are the minutes walked before
    the hold plus those since `until`.
- **After its current leg failed:** the stopped point when a hold had frozen
  it, else the point at `failed_at`.
- **Node readings:** a point of 0 reads as the leg's `from` node and 10,000 as
  its `to` node.

Hosts take the point from `present_place`, not from their own progress
arithmetic, because the reroute check compares it exactly.

A `Reroute` then checks the replacement's first leg against that place:

- **Standing at a node:** the first leg must leave that node at 0, as before.
  After a failure, a replacement may still start at any node, as before.
- **Standing mid-connection:** the first leg must start in one of two ways:
  - on the same connection, with the same ends as the movement's plans give
    it, at the same point;
  - on the reversed connection, the one whose ends are swapped, at 10,000
    minus the point.

  Anything else is `StartPointMismatch`.
- **After a failure, from a node:** a replacement that starts at a node is
  still accepted, as before. When the movement has stood on a connection (it
  stands on one, or any earlier itinerary started mid-connection, including
  one whose first leg has since reached a node), it then stands at that node:
  the endpoint, `present_place`, and the reports' `last_known_endpoint` move
  there, and a further reroute from that node is accepted. A movement that
  only ever stood at nodes keeps its endpoint and bytes, as before: after a
  failure the engine accepts a replacement from any node and keeps the
  endpoint where the movement last arrived, an older behaviour left
  unchanged.

## Formats and hashes

Byte-identical:

- `RoutingRequest` without a start, and its `RoutingCache` key.
  `ROUTING_ALGORITHM_VERSION` stays `canwu-routing.v2`.
- `RouteLeg` and `RoutePlan` with every `start_bp` 0 (the field is omitted),
  and their plan digests.
- A request with a start at 0 has the plan and key of one without a start.
- A `TransportExecution` whose endpoint is a node (the bare id string), so
  every existing correspondence and movement record. A node-start reroute of
  an execution that never stood on a connection leaves the endpoint as it
  was.
- A departure hold, and an order record without a stopped point.
- A movement report whose places are all nodes and whose hold, if any, is a
  departure hold. The report knowledge schema id stays at version 1.
- Snapshot, continuation checkpoint and journal formats: no format number
  moves.
- Within one build, a run planned with a start at 0 has the same checkpoint
  hash as the same run planned without a start.

Moves:

- `TRANSPORT_SEMANTIC_VERSION` is now `canwu-transport.v7`.
- The new `MovementLegHoldV1` and `MovementOrderRecordV1` fields above,
  present only for holds under way and stopped points.
- The arrival time of any leg held under way.
- `MOVEMENT_SEMANTIC_HASH`. Its new line is `canwu-movement plugin semantic
  hash 0.29.0: a plan's first leg may start at a point on its connection,
  refused at its far end, beyond it, or on a later leg with its own code; a
  movement stands at that point from installation; a reroute leaves from where
  the movement stands, a point on a connection included, and once it has
  stood on a connection a node-start reroute moves it to that node; a hold of
  a leg under way freezes it at its present point until the hold ends and
  delays its arrival by the minutes held, on every leg`.
- The movement report knowledge schema hash. Its new line is `canwu-movement
  movement_report knowledge schema 0.29.0: MovementReportV1 origin and
  last_known_endpoint and MovementLegObservationV1 from are RoutePlace, a node
  id or a point on a connection; MovementLegHoldV1 frozen_bp and remaining`.

Both hash values are `TODO-HASH`. The constants still hold the old values,
because plugin registration and knowledge schema registration refuse anything
that is not 64 lowercase hex digits; a literal placeholder would fail every
run. The rustdoc of each constant carries the new line and the `TODO-HASH`
note.

When the hashes are recomputed, every run that registers `MovementPlugin` gets
a new checkpoint hash, as with any semantic hash change. Records without
points, holds under way or stopped points keep their bytes.

## Known limits

- **Hand-built plans.** A hand-built plan must prorate its first leg itself
  with `prorated_leg_duration`. The engine has no network, so the executors
  check only the start point's range and position, not that the planned times
  were prorated. Plans made by `canwu-routing`, including through
  `RoutingIndex`, are prorated.
- **Cost.** The first leg's risk and resource cost are not prorated: the leg
  carries the connection's whole risk and cost.
- **Timetables.** A start mid-connection still obeys the connection's
  timetable. `Departures` slots, `Recurring` offsets, closures and
  `available_from` / `available_until` apply as for a whole traversal, so a
  traveller already on the connection waits at its point for the next slot or
  for a closure to end.
- **Double rounding** under an edge condition (see
  [Rounding rules](#rounding-rules)).
- **Reversed connection.** The network has no reverse link, and the movement
  plugin does not hold the network. The reversed connection is therefore the
  one whose ends are swapped among the execution's planned legs. A second
  connection between the same two nodes in the same direction (a parallel
  reversed road) also matches at `10,000 − bp`. The same-connection branch
  does check that the replacement's ends equal the ends the movement's plans
  give that connection.
- **Search step size.** `Step` in the search carries a `u32` start point, so
  it grows from 48 to 56 bytes on the label-correcting hot path. Only a
  route's first step is ever non-zero. No before/after figure from
  `examples/routing_scale.rs` was taken.
- **Error codes.** A persisted start point, endpoint, frozen point or stopped
  point that fails the restore checks is an `InvalidState` error
  (`InvalidDomainRecord`). So is an arrival hold without a frozen point,
  which 0.29.0 can no longer write, and a hold whose held due overflows. A plan-chain error on restore still maps through
  `InvalidOperation` (`InvalidPayload`), as before.
- **Zero-minute legs.** An ordinary leg of zero minutes reads
  `OnConnection(c, 9_999)` between its departure and its arrival at the same
  instant.
- **Untagged encoding.** `RoutePlace` is the workspace's first untagged enum.
  - It needs a self-describing format (`deserialize_any`).
  - `serde_json::from_str` with `arbitrary_precision` enabled by feature
    unification fails on `bp`.
  - A mismatch reports serde's generic "did not match any variant".
  - In-tree paths go through `serde_json::Value`, where a string is always
    `Node` and an object always `OnConnection`.
- **Reports and frozen points.** The report's `last_known_endpoint` names
  where a movement last stood by record: a start point, a reroute's start, or
  an arrival. It does not follow a frozen point; `present_place` does.

## Tests

`crates/mechanisms/canwu-routing/tests/gap_g133_routing_mid_connection_start.rs`:

- `gap_g133_first_leg_is_prorated_once_and_later_legs_follow`
- `gap_g133_start_prorates_the_condition_adjusted_minutes`
- `gap_g133_start_zero_is_no_start`: the same plan and both cache keys for a
  start at 0 on the route's own connection, another connection, a connection
  that does not leave the origin, and an unknown one.
- `gap_g133_refused_starts`: typed `StartRefused` and `InvalidStart` errors.
- `gap_g133_proration_and_progress_rounding`

`crates/mechanisms/canwu-transport/tests/gap_g133_transport_start_point.rs`:

- `gap_g133_execution_stands_at_its_start_point_until_the_leg_arrives`
- `gap_g133_node_endpoints_keep_their_bytes`
- `gap_g133_refused_start_points`: typed `LegStart` errors at installation,
  order validation and reroute.
- `gap_g133_reroute_that_leaves_mid_connection_moves_the_endpoint`
- `gap_g133_node_start_reroute_after_a_failure_mid_connection_moves_the_endpoint`
- `gap_g133_node_start_reroute_after_an_arrival_moves_the_endpoint`: started
  mid-connection, reached a node, failed on the next leg, rerouted from
  another node.

`crates/extensions/canwu-movement/tests/gap_g133_movement_mid_connection_start.rs`:

- `gap_g133_movement_starts_and_is_reported_at_its_point`: the acceptance
  case, with save/load, continuation and replay.
- `gap_g133_start_zero_keeps_bytes_and_hashes`
- `gap_g133_refused_start_points_are_recorded`
- `gap_g133_reroute_mid_leg_carries_the_present_point`: `FailLeg` with its
  cause, then the reroute at the same instant, on the reversed connection.
- `gap_g133_delay_leg_freezes_the_leg_at_its_point`: covers
  - departure-hold bytes;
  - the freeze mid-leg (arrival = hold end + minutes left);
  - a second hold keeping the point;
  - a hold after the first ended;
  - save/load and continuation taken while frozen;
  - replay.
- `gap_g133_hold_at_the_node_holds_the_leg_there`: the hold as an incident
  queued for the arrival's instant; the same hold as a command for that
  instant is rejected and the leg arrives on time.
- `gap_g133_node_reroute_after_a_failure_mid_connection_stands_at_the_node`:
  covers S1 and the stopped point, through save/load and continuation, and
  two stopped-point tamperings.
- `gap_g133_node_reroute_after_an_arrival_stands_at_the_new_node`: started
  mid-connection, reached `a`, failed on the next leg, rerouted from `b`;
  also an endpoint on a connection after the first arrival.
- `gap_g133_tampered_points_are_refused_on_restore`: two start points, four
  endpoint tamperings, two frozen-point tamperings, a stopped point on a leg
  that did not fail, and a frozen point on a departure hold. Each is refused
  by the validator in memory and by plugin activation when seeded as the
  runtime record of a new run, with `InvalidDomainRecord` and its message.
  Three forged saves are refused by the snapshot's integrity check.

Existing tests updated for the freeze rule:

- `gap_g64_movement_delay_leg.rs`
- `gap_g73_g79_g80_movement_holds_and_revocation.rs`

The hand-back lists what changed in each.
