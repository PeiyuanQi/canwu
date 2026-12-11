# Goal-Directed and One-to-Many Routing on `RoutingIndex`

Status: built on branch `fix/g123` for the next release. It answers
downstream gap G-123. No test has been run yet; the release run does that.

## The gap

> `RoutingIndex` compiles a network once and `plan_route_with_conditions`
> applies an `EdgeConditionSet` without a rebuild, but each query is a
> label-correcting search from the origin with no goal direction, bounded by
> `max_expanded_nodes` (10,000 by default), and the crate answers one
> origin-destination pair per call: a courier tree or a detection reach from
> one origin is one call per destination.

The row asks for two additions:

> `RoutingIndex::plan_route_with_bound(request, conditions, lower_bound: impl
> Fn(node) -> SimDuration)`, an A* whose caller supplies an admissible lower
> bound (CM: geodesic 里 over the class's fastest pace), the same plan as
> `plan_route_with_conditions`, digests included; and
> `RoutingIndex::reach(origin, departure_at, horizon, conditions) -> Vec<(node,
> arrival)>`, every node reached within the horizon in one search.
> **Acceptance (Canwu test):** on a 4,000-node, 20,000-connection network with
> a 200-entry overlay, 10,000 random bounded plans equal the unbounded plans
> and run at most 0.5 ms p99 in release; one `reach` equals the per-node
> plans.

## What the unbounded search computes

`FifoDijkstraV1` (the default) keeps one label per node. A label's order is
the tuple (arrival, risk, resource cost, transfers), then the legs from the
origin (`Label::cmp_key`). A candidate replaces a node's label only when it is
strictly smaller. Extending a label over a connection never lowers arrival,
risk, or cost, and always adds one transfer, so every extension is strictly
larger than its parent.

From that, the label of each node is the one fixed point of "a node's label is
the smallest extension of a smaller label". It does not depend on the order in
which nodes are settled, and the search to any destination stops with that
destination's fixed-point label. This holds even where extension is not
monotone (transfer, risk, and arrival caps, non-FIFO piecewise durations). The
plan digest is a function of the label, the request, and the two digests, so
equal labels give equal plans byte for byte.

## The contract

### `plan_route_with_bound`

```rust
pub fn plan_route_with_bound(
    &self,
    request: &RoutingRequest,
    conditions: &EdgeConditionSet,
    lower_bound: impl FnMut(&RoutingNodeRef) -> SimDuration,
) -> Result<RoutePlan, RoutingError>
```

1. **Same plan under a consistent bound.** The bound is *consistent* when, for
   every connection `u → v` the search may take, `lower_bound(u)` is at most
   the minutes from the arrival at `u` to the arrival at `v` (waiting
   included) plus `lower_bound(v)`. The destination's bound is taken as 0
   without calling the closure. A consistent bound is admissible.
   - The queue is ordered by (arrival + bound, risk, cost, transfers), then the
     node. That is the unbounded order with the arrival replaced by the key.
     The unbounded order ends with the legs; the bounded queue ends with the
     label's index in its search instead. That last field only ever orders
     two entries of one node with equal scalars, and at most one of those is
     the node's present label (the other is skipped as stale), so it changes
     no settled label, no settle order, and no budget count.
   - At one node all labels share the bound, so comparing two labels there is
     exactly the unbounded comparison. The bound only changes which node is
     settled next.
   - Under consistency the key never falls along a connection. With the extra
     transfer, an extension is still strictly larger in the new order. So the
     same fixed-point argument applies: each settled node holds the unbounded
     search's label, and so does the destination.
   - Ties need no special care. A tie on every scalar is broken by the legs,
     as in the unbounded search. The node tie-break only orders the queue,
     and the queue order never decides a label.
2. **What the bound bounds.** It bounds arrival time only, the first
   component of the objective. Risk, cost, and transfers are compared as
   before. This is why consistency on arrival is enough.
3. **Timetables.** FIFO is not assumed. The proof uses only that an extension
   never arrives earlier than its parent, and `traverse_after` guarantees
   that for every `TraversalModel` (durations are validated non-negative, and
   departure ≥ arrival at the node). Waiting for a departure or a closure only
   adds to the right-hand side of the consistency condition.
4. **Checked on every relaxation.** For each connection it relaxes, the search
   checks that the candidate's key is not below the expanded entry's key. On
   the first violation it discards its work and returns the unbounded
   search's answer. A detected violation costs time and never changes the
   plan.
   - The check is one `i128` comparison, so it runs in release builds too.
   - A violation on a connection the search never relaxes goes unseen. An
     example is a bound that overestimates at a node the search then never
     expands. The answer may then be another valid route under the request's
     policy, or a refusal where the unbounded search finds a route.
   - State is never at risk: the planner reads no simulation state, and no
     plan or refusal is kept. The index keeps only a condition table and
     search buffers between queries (see Speed), neither of which changes an
     answer.
5. **Reading the bound.** The closure is called at most once per node per
   call, and the value is kept in a per-call table. A negative bound counts as
   zero. Clamping keeps a consistent bound consistent.
6. **Budget.** `max_expanded_nodes` counts the nodes this search settles; a
   stale queue entry is not counted.
   - Under a consistent bound, a node settled here has arrival + bound ≤ the
     destination's arrival, so arrival ≤ that. Equal keys arise only where
     the bound is 0, and there the node tie-break is the same. So the search
     settles a subset of the nodes the unbounded search settles, and that
     search counts every pop, stale ones included.
   - Hence the bounded search never refuses a request the unbounded search
     answers. It may answer a request the unbounded search refuses only for
     its budget, with the plan an unlimited budget gives (a decision below).
7. **Other refusals** are the unbounded search's, in its order: unknown
   origin, unknown destination, departure past `valid_until`, then the start
   checks. The request prelude is shared code (`Search::prepare`).
8. **Mid-connection start (G-133)** works. The first leg is built as in the
   unbounded search, and the goal-directed search continues from the
   connection's `to` node.
9. **`BoundedLabelCorrectingV1`** is planned by the unbounded label-correcting
   search, and the bound is not read. That search enumerates routes in FIFO
   order and keeps the best within the budget. A goal-directed version would
   prune routes it keeps, so it could not promise the same plan.

### `reach`

```rust
pub fn reach(
    &self,
    origin: &RoutingNodeRef,
    departure_at: SimTime,
    horizon: SimDuration,
    policy: &RoutingPolicy,
    conditions: &EdgeConditionSet,
) -> Result<Vec<(RoutingNodeRef, SimTime)>, RoutingError>
```

1. **One search.** `reach` runs the `FifoDijkstraV1` search from `origin` to
   exhaustion and drops every candidate that arrives after
   `departure_at + horizon`.
   - A dropped candidate never decides a node inside the horizon. Arrivals
     never fall along a route, so every prefix of a route to such a node is
     inside the horizon too, and a dropped label could only have stood at a
     node outside it.
   - So each listed node holds the label the unbounded search gives it. Its
     arrival equals `estimated_arrival_at` of `plan_route_with_conditions`
     to that node with the same origin, departure, policy, and conditions.
     That is the arrival of the label the search keeps: at each node, the
     least (arrival, risk, cost, transfers, then legs) of the extensions of
     its predecessors' kept labels that the policy's limits allow. It is not
     a search of every route within the limits. Under a cap or a timetable
     that is not first-in, first-out the arrival need not be the earliest
     possible, and a node can go unlisted (and its plan be `NoKnownRoute`)
     although a route within the limits exists. For example, with
     `max_transfers` 2 and a→x 2, x→b 3, a→b 10, b→d 10, `b` keeps the
     two-transfer label via `x` and `d` is not reached, although a-b-d is
     within the limits.
   - A node is listed exactly when that plan arrives within the horizon
     (inclusive), provided the plan stays within its own
     `max_expanded_nodes`. The plan counts every queue pop, stale ones
     included, so under a smaller budget it can refuse a node `reach` lists.
2. **Order.** The list is sorted by node id, each node once. The origin is
   listed at `departure_at`.
3. **Horizon edges.** A negative horizon reaches nothing. A horizon past the
   representable `SimTime` range has no limit. `policy.max_arrival_at` still
   applies.
4. **Budget.** `max_expanded_nodes` counts settled nodes, so it is a true node
   count for a one-to-many search. A search that would settle more is refused
   as `ExpansionBudgetExceeded`. With the default 10,000 a 4,000-node network
   never hits it.
5. **Algorithm.** `policy.algorithm` is not consulted. `reach` is the
   one-to-many form of `FifoDijkstraV1`, and its equality is stated against
   `FifoDijkstraV1` plans.
6. **Refusals.** An unknown origin is `UnknownOrigin`. A departure after the
   index's `valid_until` is `SearchHorizonExceeded`.
7. **No mid-connection start.** The row's signature has no start. A host plans
   the first leg, then calls `reach` from the connection's `to` node at the
   leg's arrival. The first leg's risk, cost, and transfer then do not count
   toward the policy's limits.

### Speed

- Both searches look conditions up adaptively. They start as the unbounded
  search does, with one ordered lookup by id string per relaxed connection.
  After 2 × (overlaid connections) relaxations they build a table of the
  overlaid connections by stored position (overlaid × log(connections)
  string comparisons), once per condition set and network: the index keeps
  the last set's table and a later search under a set with the same digest
  starts with it. From then on a relaxed connection costs a bit test, and
  an overlaid one an integer binary search. The conditions found are the
  same either way, so no answer changes.
  - **The cutoff, 2 × overlaid connections, and why.** Building the table
    costs about log2(connections) string comparisons per overlaid connection
    (about 14 on 20,000 connections). A lookup by id costs at least
    log2(overlaid) (about 8 on 200), and more in practice, because the
    `BTreeMap` scans each node. In this model the two break even after
    overlaid × log2(connections) / log2(overlaid) relaxations. On 20,000
    connections that is about 2.2 × overlaid at 100, 1.9 × at 200 and 1.1 ×
    at 10,000, and lower once the scans are counted: about 1 to 2 ×
    overlaid.
  - A search that stops before the cutoff never builds the table, so it pays
    exactly the unbounded search's lookup cost. That covers a short courier
    plan under a campaign-wide set of thousands of closures (review r1, R5).
  - A search that passes the cutoff spends on lookups, in the model, at most
    1 + 2 × log2(overlaid) / log2(connections) times what the better fixed
    choice would: about 2.1 at 200 overlaid and 2.9 at 10,000, so within
    about 3×.
  - A fixed cutoff on the set's size alone (for example overlaid ≤ nodes / 8)
    was rejected: it cannot tell a 30-node plan from a 3,000-node one, and
    the short plan would pay for a table it never uses.
- A candidate's scalars are compared before anything is stored for it.
  - The goal-directed search keeps its labels in a per-search arena and
    allocates no route step until it reaches the destination, where it
    builds the winning route's steps once.
  - `reach` allocates a step only for a better label, or to break a tie on
    every scalar.
- **What an index keeps between queries, for hosts budgeting memory.** The
  compiled network, shared by an index's clones and cuts and freed with the
  last of them, keeps one condition table (a copy of the last set's
  conditions on the network plus one bit per connection) and, for bounded
  plans only, one search workspace per bounded search running at once, at
  most the machine's available parallelism (4 when unknown). Between
  queries a workspace holds at most 544 bytes per node plus 32 KiB (about
  2.2 MB at 4,000 nodes; larger buffers are shrunk when a search ends);
  during a search it can grow to about 530 bytes per connection in the
  worst case, an exhaustive search.
- Neither change touches the unbounded searches, which keep their code paths.

## Alternatives rejected

- **A\* with reopening, trusting admissibility alone.** Under caps or non-FIFO
  timetables, an admissible but inconsistent bound can settle a node with a
  worse label. Extending that label can then beat the fixed point elsewhere,
  so the plan differs with no way to notice. Checking consistency where it is
  used, and falling back, keeps the promise wherever the check can see.
- **A `Fn(node) -> Option<SimDuration>` bound** (`None` = cannot reach). This
  adds pruning power but also a new way to be wrong. The row's signature is
  kept.
- **A new `ReachRequest` type or a `RoutingRequest` input for `reach`.** This
  is a larger surface. The row's four arguments plus the policy are enough,
  because a class's courier needs `allowed_modes` and the caps.
- **A new `RoutingError` variant** for a label-correcting `reach` or an
  inconsistent bound. A breaking enum change for cases that have a
  well-defined answer.
- **Counting stale pops in the bounded budget, as the unbounded search
  does.** The stale-pop count of the goal-directed search is not bounded by
  the unbounded one, so the bounded search could refuse where the unbounded
  search answers.

## Persistence and replay

- Nothing is persisted. `canwu-routing` reads no simulation state, and both
  additions read a compiled index and return values. What the index keeps
  between queries (a condition table and search buffers, see Speed) is never
  persisted, hashed, or compared, and changes no answer.
- No format number moves. `ROUTING_ALGORITHM_VERSION` stays
  `canwu-routing.v2`: a bounded plan is byte-identical to the unbounded plan,
  digest included.
- `RoutingCache::index_key` keys a bounded plan correctly, because it is the
  plan that key names.
- No plugin semantic hash moves, because no plugin's behaviour changes.
- A 0.30.0 save loads and replays unchanged.

## Known limits

- **Undetected bound errors.** A bound that is wrong only on connections the
  search never relaxes can change the answer (contract 4). The engine cannot
  check what it does not visit without losing the speed it was asked for.
- **Budget asymmetry.** Under a consistent bound, `plan_route_with_bound` may
  answer a request `plan_route_with_conditions` refuses for its expansion
  budget alone.
- **No goal direction for `BoundedLabelCorrectingV1`.** It is planned
  unbounded.
- **No mid-connection start in `reach`.**
- **Speed depends on the bound.** Goal direction helps only as much as the
  bound is tight.
  - The acceptance network's bound is the rounded-down straight-line
    distance. Its connections take 1.000 to 1.099 times their length, plus
    grid detours and ferry waits.
  - A looser bound (for example, a fastest pace far above the usual) settles
    more nodes.
  - The 0.5 ms p99 is measured by the release-only test on that network, not
    promised for every network.

## Acceptance mapping

| Row text | Code | Test |
| --- | --- | --- |
| `plan_route_with_bound(request, conditions, lower_bound)` | `RoutingIndex::plan_route_with_bound`, `Search::solve_bounded`, `Search::solve_goal_directed` | `bounded_plans_equal_unbounded_plans_on_the_acceptance_network` (binding transfer, risk, and arrival caps, a binding arrival cap refusing on both sides, and at least one binding risk cap that still routes by another route; non-FIFO `Departures` and `Piecewise` connections; `available_until`), `the_bound_narrows_the_search` |
| the same plan as `plan_route_with_conditions`, digests included | the shared fixed point (above), the fallback on a detected violation | the same test (whole `Result` equality), `ties_are_broken_by_the_legs_as_in_the_unbounded_search`, `a_detected_inconsistent_bound_falls_back_to_the_unbounded_plan`, `bound_violations_fall_back_or_stay_valid_routes`, `the_budget_counts_settled_nodes` (incl. a stale pop under a budget of 4) |
| `reach(origin, departure_at, horizon, conditions)`, every node within the horizon in one search | `RoutingIndex::reach`, `Search::reach` | `one_reach_equals_the_per_node_plans` (also under binding caps), `reach_lists_exactly_the_nodes_within_the_horizon`, `the_budget_counts_settled_nodes` |
| 4,000 nodes, 20,000 connections, 200-entry overlay | the test's seeded generator (`Fixture::generate`) | all of the above |
| 10,000 random bounded plans equal the unbounded plans, at most 0.5 ms p99 in release; one `reach` equals the per-node plans | — | `acceptance_ten_thousand_bounded_plans_and_a_full_reach` (`#[ignore]`, release only) |

Run the acceptance with
`cargo test --release -p canwu-routing --test gap_g123_routing_bound_and_reach -- --ignored --nocapture`.
