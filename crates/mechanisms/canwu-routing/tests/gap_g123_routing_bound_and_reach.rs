//! Downstream gap G-123: `RoutingIndex::plan_route_with_bound` (A* under a
//! caller's lower bound) returns the plan `plan_route_with_conditions`
//! returns, digest included, and `RoutingIndex::reach` lists every node
//! reached within a horizon with the arrival of the per-node plan.
//!
//! The acceptance network is generated from a fixed seed: 4,000 nodes on a
//! jittered 80 × 50 grid (cells 100 units apart), joined along the grid and
//! one diagonal per cell into exactly 20,000 connections, some one-way, under
//! a 200-entry `EdgeConditionSet` of closures and slow-downs. Most roads are
//! ridden at once; some are timetabled river crossings
//! (`TraversalModel::Recurring`), and some are not first-in, first-out: sea
//! ferries whose slow and fast boats alternate (`Departures`) and congested
//! roads (`Piecewise`). A few roads close for good part-way through
//! (`available_until`). A connection takes at least its rounded-up length in
//! minutes, and no overlay speeds one up, so the rounded-down straight-line
//! distance to the destination is a consistent lower bound (the pace is one
//! unit a minute). A quarter of the equality requests carry a transfer, risk,
//! or arrival cap. A binding arrival cap always refuses (arrivals never fall
//! along a route), so it checks that both searches refuse alike; a risk cap
//! set just below an uncapped plan's risk forces a route the cap allows.

use canwu_routing::{
    DepartureSlot, DurationSample, EdgeConditionEffect, EdgeConditionOverlay, EdgeConditionRef,
    EdgeConditionSet, PlanningSnapshot, RoutePlan, RouteStart, RoutingAlgorithm, RoutingConnection,
    RoutingConnectionRef, RoutingEndpoint, RoutingEndpointKind, RoutingError, RoutingIndex,
    RoutingNetwork, RoutingNodeRef, RoutingPolicy, RoutingRequest, TransferMode, TraversalModel,
};
use canwu_time::{SimDuration, SimTime};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

const COLUMNS: usize = 80;
const ROWS: usize = 50;
const SPACING: i64 = 100;
const JITTER: i64 = 60;
const CONNECTIONS: usize = 20_000;
const OVERLAYS: usize = 200;
const NETWORK_SEED: u64 = 0x6123_0000_0000_0001;
const REQUEST_SEED: u64 = 0x6123_0000_0000_0002;
const DEPARTURE_SPREAD: i64 = 2 * SimTime::MINUTES_PER_DAY;
/// How long the ferry timetables and congestion samples run.
const TIMETABLE_DAYS: i64 = 10;

/// `SplitMix64`: a fixed, dependency-free stream for the generator.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// Uniform in `low..high`.
    fn range(&mut self, low: i64, high: i64) -> i64 {
        let span = u64::try_from(high - low).expect("a non-empty range");
        low + i64::try_from(self.next() % span).expect("a span below i64::MAX")
    }

    fn index(&mut self, length: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(length).expect("a small length"))
            .expect("an index below the length")
    }
}

fn squared_distance(left: (i64, i64), right: (i64, i64)) -> u64 {
    let dx = (left.0 - right.0).unsigned_abs();
    let dy = (left.1 - right.1).unsigned_abs();
    dx * dx + dy * dy
}

fn floor_distance(left: (i64, i64), right: (i64, i64)) -> i64 {
    i64::try_from(squared_distance(left, right).isqrt()).expect("a small distance")
}

fn ceil_distance(left: (i64, i64), right: (i64, i64)) -> i64 {
    let squared = squared_distance(left, right);
    let root = squared.isqrt();
    i64::try_from(if root * root < squared {
        root + 1
    } else {
        root
    })
    .expect("a small distance")
}

fn policy() -> RoutingPolicy {
    RoutingPolicy {
        algorithm: RoutingAlgorithm::FifoDijkstraV1,
        max_expanded_nodes: 1_000_000,
        max_transfers: 1_000,
        ..RoutingPolicy::default()
    }
}

/// A policy with one limit that binds on many random pairs: a transfer cap,
/// a risk cap, or an arrival cap.
fn capped_policy(stream: &mut Stream, departure_at: SimTime) -> RoutingPolicy {
    let mut capped = policy();
    match stream.range(0, 3) {
        0 => capped.max_transfers = usize::try_from(stream.range(15, 41)).expect("a small cap"),
        1 => {
            capped.max_risk_per_mille = u64::try_from(stream.range(20, 61)).expect("a small cap");
        }
        _ => {
            capped.max_arrival_at = departure_at.checked_add(SimDuration::minutes(stream.range(
                SimTime::MINUTES_PER_DAY / 2,
                3 * SimTime::MINUTES_PER_DAY / 2,
            )));
        }
    }
    capped
}

fn request_to(
    origin: &RoutingNodeRef,
    destination: &RoutingNodeRef,
    departure_at: SimTime,
    policy: &RoutingPolicy,
) -> RoutingRequest {
    RoutingRequest {
        origin: origin.clone(),
        destination: destination.clone(),
        departure_at,
        policy: policy.clone(),
        start: None,
    }
}

struct Fixture {
    index: RoutingIndex,
    conditions: EdgeConditionSet,
    /// Node ids by grid cell (`row * COLUMNS + column`).
    nodes: Vec<RoutingNodeRef>,
    positions: HashMap<RoutingNodeRef, (i64, i64)>,
    /// Outgoing connection ids by grid cell.
    outgoing: Vec<Vec<RoutingConnectionRef>>,
}

fn cell_of(row: usize, column: usize) -> usize {
    row * COLUMNS + column
}

/// One point per cell, jittered inside it.
fn grid_points(stream: &mut Stream) -> Vec<(i64, i64)> {
    (0..ROWS * COLUMNS)
        .map(|index| {
            let row = i64::try_from(index / COLUMNS).expect("a small row");
            let column = i64::try_from(index % COLUMNS).expect("a small column");
            (
                column * SPACING + stream.range(0, JITTER + 1),
                row * SPACING + stream.range(0, JITTER + 1),
            )
        })
        .collect()
}

/// Grid neighbours and one diagonal per cell, alternating, so the roads form
/// triangles.
fn grid_roads() -> Vec<(usize, usize)> {
    let mut roads = Vec::new();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            if column + 1 < COLUMNS {
                roads.push((cell_of(row, column), cell_of(row, column + 1)));
            }
            if row + 1 < ROWS {
                roads.push((cell_of(row, column), cell_of(row + 1, column)));
                let even = (row + column).is_multiple_of(2);
                if even && column + 1 < COLUMNS {
                    roads.push((cell_of(row, column), cell_of(row + 1, column + 1)));
                } else if !even && column > 0 {
                    roads.push((cell_of(row, column), cell_of(row + 1, column - 1)));
                }
            }
        }
    }
    roads
}

/// A sea ferry sailing every three hours for `TIMETABLE_DAYS`, its boats
/// alternately slow (300 minutes more) and fast: the slow boat leaving at
/// `t` lands after the fast one leaving at `t + 180`, so the connection is
/// not first-in, first-out. Every boat takes at least `minutes`.
fn ferry(first: i64, minutes: i64) -> TraversalModel {
    TraversalModel::Departures {
        slots: (0..TIMETABLE_DAYS * 8)
            .map(|slot| DepartureSlot {
                departure_at: SimTime::from_minutes(first + slot * 180),
                duration: SimDuration::minutes(if slot % 2 == 0 {
                    minutes + 300
                } else {
                    minutes
                }),
            })
            .collect(),
    }
}

/// A road whose duration changes every six hours for `TIMETABLE_DAYS`,
/// alternately congested (400 minutes more) and clear: leaving just before
/// a clear spell lands after leaving at its start, so the connection is not
/// first-in, first-out. Every spell takes at least `minutes`.
fn congested_road(minutes: i64) -> TraversalModel {
    TraversalModel::Piecewise {
        samples: (0..TIMETABLE_DAYS * 4)
            .map(|sample| DurationSample {
                from: SimTime::from_minutes(sample * 360),
                duration: SimDuration::minutes(if sample % 2 == 0 {
                    minutes + 400
                } else {
                    minutes
                }),
            })
            .collect(),
    }
}

/// Exactly `CONNECTIONS` directed connections: two per road, except one for
/// each one-way road. A connection takes its rounded-up length times 1.000
/// to 1.099, rounded up. Of a hundred roads, six are river crossings that
/// sail twice every four hours, two are slow-and-fast sea ferries
/// ([`ferry`], `TransferMode::Sea`), and two are congested roads
/// ([`congested_road`], `TransferMode::RoadVehicle`); the rest are ridden at
/// once. One connection in fifty closes for good between half a day and
/// three days in.
fn road_connections(
    stream: &mut Stream,
    nodes: &[RoutingNodeRef],
    points: &[(i64, i64)],
) -> (Vec<RoutingConnection>, Vec<Vec<RoutingConnectionRef>>) {
    let roads = grid_roads();
    let one_way = 2 * roads.len() - CONNECTIONS;
    assert!(one_way <= roads.len(), "the grid holds enough roads");
    let mut one_way_roads = vec![false; roads.len()];
    let mut marked = 0;
    while marked < one_way {
        let road = stream.index(roads.len());
        if !one_way_roads[road] {
            one_way_roads[road] = true;
            marked += 1;
        }
    }
    let mut connections = Vec::with_capacity(CONNECTIONS);
    let mut outgoing = vec![Vec::new(); nodes.len()];
    for (road, &(left, right)) in roads.iter().enumerate() {
        let kind = stream.range(0, 100);
        let directions: &[(usize, usize)] = if !one_way_roads[road] {
            &[(left, right), (right, left)]
        } else if stream.range(0, 2) == 0 {
            &[(left, right)]
        } else {
            &[(right, left)]
        };
        for &(from, to) in directions {
            let length = ceil_distance(points[from], points[to]);
            // Positive, so adding 999 rounds the division up.
            let minutes = (length * stream.range(1_000, 1_100) + 999) / 1_000;
            let (mode, traversal) = match kind {
                0..6 => {
                    let first = stream.range(0, 120);
                    (
                        TransferMode::RiverBoat,
                        TraversalModel::Recurring {
                            period: SimDuration::minutes(240),
                            offsets: vec![
                                SimDuration::minutes(first),
                                SimDuration::minutes(first + 120),
                            ],
                            duration: SimDuration::minutes(minutes),
                        },
                    )
                }
                6..8 => (TransferMode::Sea, ferry(stream.range(0, 180), minutes)),
                8..10 => (TransferMode::RoadVehicle, congested_road(minutes)),
                _ => (
                    TransferMode::Horse,
                    TraversalModel::Fixed {
                        duration: SimDuration::minutes(minutes),
                    },
                ),
            };
            let available_until = (stream.range(0, 50) == 0).then(|| {
                SimTime::from_minutes(
                    stream.range(SimTime::MINUTES_PER_DAY / 2, 3 * SimTime::MINUTES_PER_DAY),
                )
            });
            let id = RoutingConnectionRef::new(format!("c/{:05}", connections.len()));
            outgoing[from].push(id.clone());
            connections.push(RoutingConnection {
                id,
                from: nodes[from].clone(),
                to: nodes[to].clone(),
                mode,
                traversal,
                available_from: None,
                available_until,
                risk_per_mille: u32::try_from(stream.range(0, 4)).expect("a small risk"),
                resource_cost: u64::try_from(stream.range(1, 10)).expect("a small cost"),
            });
        }
    }
    assert_eq!(connections.len(), CONNECTIONS);
    (connections, outgoing)
}

/// `OVERLAYS` overlays on distinct connections (97 is prime to 20,000), so
/// no two adjustments share a connection: closures and slow-downs inside the
/// first three days. None speeds a connection up.
fn overlays(stream: &mut Stream, connections: &[RoutingConnection]) -> EdgeConditionSet {
    let overlays = (0..OVERLAYS)
        .map(|entry| {
            let connection = connections[(entry * 97) % CONNECTIONS].id.clone();
            let window_from = stream.range(0, 3 * SimTime::MINUTES_PER_DAY);
            let window_until = window_from + stream.range(120, 720);
            let effect = if entry.is_multiple_of(2) {
                EdgeConditionEffect::Closed
            } else {
                EdgeConditionEffect::Adjusted {
                    duration_per_mille: u32::try_from(stream.range(1_000, 3_000))
                        .expect("a small multiplier"),
                    resource_cost_per_mille: u32::try_from(stream.range(0, 2_000))
                        .expect("a small multiplier"),
                    risk_per_mille: (entry % 4 == 1)
                        .then(|| u32::try_from(stream.range(0, 50)).expect("a small risk")),
                }
            };
            EdgeConditionOverlay {
                id: EdgeConditionRef::new(format!("overlay/{entry:03}")),
                connection,
                window_from: SimTime::from_minutes(window_from),
                window_until: SimTime::from_minutes(window_until),
                effect,
            }
        })
        .collect();
    EdgeConditionSet::new(overlays).expect("valid overlays")
}

impl Fixture {
    fn generate() -> Self {
        let mut stream = Stream(NETWORK_SEED);
        let nodes = (0..ROWS * COLUMNS)
            .map(|index| {
                RoutingNodeRef::new(format!("n/{:02}/{:02}", index / COLUMNS, index % COLUMNS))
            })
            .collect::<Vec<_>>();
        let points = grid_points(&mut stream);
        let (connections, outgoing) = road_connections(&mut stream, &nodes, &points);
        let conditions = overlays(&mut stream, &connections);
        let endpoints = nodes
            .iter()
            .map(|id| RoutingEndpoint {
                id: id.clone(),
                kind: RoutingEndpointKind::Settlement,
            })
            .collect();
        let network =
            RoutingNetwork::new("g123.v1", endpoints, connections).expect("a valid network");
        let index = RoutingIndex::new(PlanningSnapshot {
            observer: "acceptance".to_owned(),
            observed_at: SimTime::EPOCH,
            valid_until: None,
            knowledge_cut: "cut:1".to_owned(),
            topology_version: "g123.v1".to_owned(),
            timetable_version: Some("g123.timetable.v1".to_owned()),
            network,
        })
        .expect("a valid snapshot");
        assert!(index.unmatched_conditions(&conditions).is_empty());
        let positions = nodes.iter().cloned().zip(points).collect();
        Self {
            index,
            conditions,
            nodes,
            positions,
            outgoing,
        }
    }

    /// The straight-line minutes to `destination` at one unit a minute,
    /// rounded down: consistent on this network.
    fn bound_to(
        &self,
        destination: &RoutingNodeRef,
    ) -> impl Fn(&RoutingNodeRef) -> SimDuration + '_ {
        let target = self.positions[destination];
        move |node: &RoutingNodeRef| {
            SimDuration::minutes(floor_distance(self.positions[node], target))
        }
    }

    /// A random pair and departure; one request in eight starts part-way
    /// along one of the origin's connections. With `caps`, one request in
    /// four carries a [`capped_policy`].
    fn random_request(&self, stream: &mut Stream, caps: bool) -> RoutingRequest {
        let origin = stream.index(self.nodes.len());
        let destination = stream.index(self.nodes.len());
        let departure_at = SimTime::from_minutes(stream.range(0, DEPARTURE_SPREAD));
        let start =
            (stream.range(0, 8) == 0 && !self.outgoing[origin].is_empty()).then(|| RouteStart {
                connection: self.outgoing[origin][stream.index(self.outgoing[origin].len())]
                    .clone(),
                start_bp: u32::try_from(stream.range(1, 10_000)).expect("a basis point"),
            });
        let policy = if caps && stream.range(0, 4) == 0 {
            capped_policy(stream, departure_at)
        } else {
            policy()
        };
        RoutingRequest {
            origin: self.nodes[origin].clone(),
            destination: self.nodes[destination].clone(),
            departure_at,
            policy,
            start,
        }
    }

    /// Checks one `reach` under `policy` against the per-node plans of every
    /// `stride`-th node: a listed node's plan arrives at the listed instant,
    /// and an unlisted node's plan arrives after the horizon or finds no
    /// route.
    fn assert_reach_matches_plans(
        &self,
        origin: &RoutingNodeRef,
        departure_at: SimTime,
        horizon: SimDuration,
        policy: &RoutingPolicy,
        reached: &[(RoutingNodeRef, SimTime)],
        stride: usize,
    ) {
        assert!(
            reached.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "reach lists nodes in id order, once each"
        );
        let arrivals = reached.iter().cloned().collect::<BTreeMap<_, _>>();
        assert_eq!(arrivals.get(origin), Some(&departure_at));
        let limit = departure_at.checked_add(horizon).expect("a small horizon");
        for node in self.nodes.iter().step_by(stride) {
            let plan = self.index.plan_route_with_conditions(
                &request_to(origin, node, departure_at, policy),
                &self.conditions,
            );
            match (arrivals.get(node), plan) {
                (Some(arrival), Ok(plan)) => assert_eq!(
                    plan.estimated_arrival_at,
                    *arrival,
                    "reach and the plan to {} disagree",
                    node.as_str()
                ),
                (None, Ok(plan)) => assert!(
                    plan.estimated_arrival_at > limit,
                    "{} is reached within the horizon but not listed",
                    node.as_str()
                ),
                (None, Err(RoutingError::NoKnownRoute)) => {}
                (listed, plan) => panic!(
                    "reach lists {} as {listed:?} but the plan is {plan:?}",
                    node.as_str()
                ),
            }
        }
    }
}

/// The cap of `capped` that `free`, the plan without caps, breaks, if any
/// (a [`capped_policy`] sets one cap).
fn binding_cap(free: &RoutePlan, capped: &RoutingPolicy) -> Option<&'static str> {
    if free.cost.transfers > capped.max_transfers {
        Some("transfers")
    } else if free.cost.risk_per_mille > capped.max_risk_per_mille {
        Some("risk")
    } else if capped
        .max_arrival_at
        .is_some_and(|limit| free.estimated_arrival_at > limit)
    {
        Some("arrival")
    } else {
        None
    }
}

/// Risk caps one to five below each uncapped plan's risk, over up to 30
/// plans: bounded and unbounded plans are equal for every one, and the
/// answer is whether some capped plan still routes (by legs other than the
/// uncapped plan's, since it breaks no cap).
fn risk_caps_reroute(fixture: &Fixture, free_plans: &[(RoutingRequest, RoutePlan)]) -> bool {
    for (request, free) in free_plans.iter().take(30) {
        let mut rerouted = false;
        for cut in 1..=5 {
            let Some(cap) = free.cost.risk_per_mille.checked_sub(cut) else {
                break;
            };
            let capped = RoutingRequest {
                policy: RoutingPolicy {
                    max_risk_per_mille: cap,
                    ..policy()
                },
                ..request.clone()
            };
            let unbounded = fixture
                .index
                .plan_route_with_conditions(&capped, &fixture.conditions);
            assert_eq!(
                fixture.index.plan_route_with_bound(
                    &capped,
                    &fixture.conditions,
                    fixture.bound_to(&capped.destination),
                ),
                unbounded,
                "request {capped:?}"
            );
            if let Ok(plan) = unbounded {
                assert_ne!(plan.legs, free.legs);
                rerouted = true;
            }
        }
        if rerouted {
            return true;
        }
    }
    false
}

/// Bounded plans equal unbounded plans, whole plan and digest, for random
/// pairs on the acceptance network: requests that start part-way along a
/// connection, routes over connections that are not first-in, first-out,
/// and requests whose transfer, risk, or arrival cap binds (the uncapped
/// plan breaks the cap). A binding arrival cap always refuses, on both
/// sides: it checks refusal equality. At least one binding risk cap must
/// still find a route, necessarily another one than the uncapped plan's:
/// that is where the search must rebuild the labels a cap forces off the
/// best route. Risk caps set one to five below an uncapped plan's risk
/// supply that case whatever the random caps draw. A zero bound (plain
/// Dijkstra order) gives the same plans too.
#[test]
fn bounded_plans_equal_unbounded_plans_on_the_acceptance_network() {
    const PAIRS: usize = 200;
    let fixture = Fixture::generate();
    let mut stream = Stream(REQUEST_SEED);
    let (mut uncapped, mut planned, mut started) = (0, 0, 0);
    let mut caps_binding = BTreeSet::new();
    let mut caps_rerouting = BTreeSet::new();
    let mut free_plans = Vec::new();
    let mut non_fifo_modes = BTreeSet::new();
    for _ in 0..PAIRS {
        let request = fixture.random_request(&mut stream, true);
        let unbounded = fixture
            .index
            .plan_route_with_conditions(&request, &fixture.conditions);
        let bounded = fixture.index.plan_route_with_bound(
            &request,
            &fixture.conditions,
            fixture.bound_to(&request.destination),
        );
        assert_eq!(bounded, unbounded, "request {request:?}");
        started += usize::from(request.start.is_some());
        if let Ok(plan) = &unbounded {
            non_fifo_modes.extend(
                plan.legs
                    .iter()
                    .map(|leg| leg.mode)
                    .filter(|mode| matches!(mode, TransferMode::Sea | TransferMode::RoadVehicle)),
            );
        }
        if request.policy == policy() {
            uncapped += 1;
            planned += usize::from(unbounded.is_ok());
            if let Ok(plan) = unbounded
                && request.start.is_none()
                && plan.legs.len() >= 10
            {
                free_plans.push((request, plan));
            }
            continue;
        }
        // Which cap binds: the same request without it plans past the cap.
        let free = fixture.index.plan_route_with_conditions(
            &RoutingRequest {
                policy: policy(),
                ..request.clone()
            },
            &fixture.conditions,
        );
        if let Ok(free) = free
            && let Some(kind) = binding_cap(&free, &request.policy)
        {
            caps_binding.insert(kind);
            // A capped plan that still routes breaks no cap, so it is
            // another route than the free plan's.
            if unbounded.is_ok() {
                caps_rerouting.insert(kind);
            }
        }
    }
    assert!(
        !caps_rerouting.contains("arrival"),
        "a binding arrival cap refuses"
    );

    if risk_caps_reroute(&fixture, &free_plans) {
        caps_rerouting.insert("risk");
    }
    assert!(
        caps_rerouting.contains("risk"),
        "a binding risk cap still finds a route: {caps_rerouting:?}"
    );
    assert!(planned * 2 > uncapped, "most uncapped pairs have a route");
    assert!(
        started > 0,
        "some requests start part-way along a connection"
    );
    assert_eq!(
        caps_binding.len(),
        3,
        "every kind of cap binds on some request: {caps_binding:?}"
    );
    assert_eq!(
        non_fifo_modes.len(),
        2,
        "some plans take a slow-and-fast ferry and a congested road: {non_fifo_modes:?}"
    );

    for _ in 0..20 {
        let request = fixture.random_request(&mut stream, true);
        assert_eq!(
            fixture.index.plan_route_with_bound(
                &request,
                &fixture.conditions,
                |_: &RoutingNodeRef| { SimDuration::ZERO }
            ),
            fixture
                .index
                .plan_route_with_conditions(&request, &fixture.conditions),
        );
    }
}

/// One `reach` equals the per-node plans on the acceptance network (every
/// 40th node here; every node in the release acceptance test), and so does
/// one under a policy whose transfer and risk caps bind.
#[test]
fn one_reach_equals_the_per_node_plans() {
    let fixture = Fixture::generate();
    let origin = fixture.nodes[cell_of(24, 40)].clone();
    let departure_at = SimTime::from_minutes(600);
    let horizon = SimDuration::days(2);
    let capped = RoutingPolicy {
        max_transfers: 12,
        max_risk_per_mille: 15,
        ..policy()
    };
    let mut sizes = Vec::new();
    for policy in [policy(), capped] {
        let reached = fixture
            .index
            .reach(&origin, departure_at, horizon, &policy, &fixture.conditions)
            .expect("a reach");
        assert!(
            reached.len() > 1 && reached.len() < fixture.nodes.len(),
            "the horizon cuts the network"
        );
        fixture.assert_reach_matches_plans(&origin, departure_at, horizon, &policy, &reached, 40);
        sizes.push(reached.len());
    }
    assert!(sizes[1] < sizes[0], "the caps bind: {sizes:?}");
}

/// The bound narrows the search. For a long route, the unbounded search
/// settles every node whose plan arrives before the destination's (`reach`
/// to one minute before lists them) and then the destination, so that many
/// nodes as its budget refuses it. Under the straight-line bound the
/// goal-directed search settles only nodes whose arrival plus bound is at
/// most the destination's arrival, far fewer, and answers within the same
/// budget with the unbounded plan. A bound the search ignored (plain
/// Dijkstra order) would be refused too.
#[test]
fn the_bound_narrows_the_search() {
    let fixture = Fixture::generate();
    let mut stream = Stream(REQUEST_SEED ^ 0x0004_0000);
    let mut checked = 0;
    for _ in 0..60 {
        let request = fixture.random_request(&mut stream, false);
        if request.start.is_some() {
            continue;
        }
        let Ok(plan) = fixture
            .index
            .plan_route_with_conditions(&request, &fixture.conditions)
        else {
            continue;
        };
        if plan.legs.len() < 20 {
            continue;
        }
        let travel = plan
            .estimated_arrival_at
            .checked_sub(request.departure_at)
            .expect("arrival after departure");
        let settled_before = fixture
            .index
            .reach(
                &request.origin,
                request.departure_at,
                SimDuration::minutes(travel.as_minutes() - 1),
                &request.policy,
                &fixture.conditions,
            )
            .expect("a reach")
            .len();
        let budgeted = RoutingRequest {
            policy: RoutingPolicy {
                max_expanded_nodes: settled_before,
                ..request.policy.clone()
            },
            ..request.clone()
        };
        assert_eq!(
            fixture
                .index
                .plan_route_with_conditions(&budgeted, &fixture.conditions),
            Err(RoutingError::ExpansionBudgetExceeded),
            "request {request:?}"
        );
        assert_eq!(
            fixture.index.plan_route_with_bound(
                &budgeted,
                &fixture.conditions,
                fixture.bound_to(&request.destination),
            ),
            Ok(plan),
            "request {request:?} within {settled_before} settled nodes"
        );
        checked += 1;
    }
    assert!(checked >= 10, "enough long routes: {checked}");
}

fn node(id: &str) -> RoutingNodeRef {
    RoutingNodeRef::new(id)
}

fn road(id: &str, from: &str, to: &str, minutes: i64) -> RoutingConnection {
    RoutingConnection {
        id: RoutingConnectionRef::new(id),
        from: node(from),
        to: node(to),
        mode: TransferMode::Horse,
        traversal: TraversalModel::Fixed {
            duration: SimDuration::minutes(minutes),
        },
        available_from: None,
        available_until: None,
        risk_per_mille: 0,
        resource_cost: 1,
    }
}

/// A network of relay stations `a`, `b`, `c`, `d` joined by `roads`.
fn four_stations(version: &str, roads: Vec<RoutingConnection>) -> RoutingIndex {
    let network = RoutingNetwork::new(
        version,
        ["a", "b", "c", "d"]
            .into_iter()
            .map(|id| RoutingEndpoint {
                id: node(id),
                kind: RoutingEndpointKind::RelayStation,
            })
            .collect(),
        roads,
    )
    .expect("a valid network");
    RoutingIndex::new(PlanningSnapshot {
        observer: "courier".to_owned(),
        observed_at: SimTime::EPOCH,
        valid_until: None,
        knowledge_cut: "cut:1".to_owned(),
        topology_version: version.to_owned(),
        timetable_version: None,
        network,
    })
    .expect("a valid snapshot")
}

/// `a → b → d` takes 20 minutes, `a → c → d` 35.
fn diamond() -> RoutingIndex {
    four_stations(
        "diamond.v1",
        vec![
            road("a-b", "a", "b", 10),
            road("b-d", "b", "d", 10),
            road("a-c", "a", "c", 5),
            road("c-d", "c", "d", 30),
        ],
    )
}

fn bound_table(entries: &[(&str, i64)]) -> impl Fn(&RoutingNodeRef) -> SimDuration + use<> {
    let table = entries
        .iter()
        .map(|(id, minutes)| (node(id), *minutes))
        .collect::<BTreeMap<_, _>>();
    move |id: &RoutingNodeRef| SimDuration::minutes(table.get(id).copied().unwrap_or(0))
}

/// A violation the search relaxes falls back to the unbounded plan; one it
/// never relaxes still yields a valid route, never a panic or a corrupt
/// plan. A label-correcting policy and a start at the destination ignore the
/// bound; a mid-connection start is planned as the unbounded search plans
/// it.
#[test]
fn bound_violations_fall_back_or_stay_valid_routes() {
    let index = diamond();
    let conditions = EdgeConditionSet::default();
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    let unbounded = index
        .plan_route_with_conditions(&request, &conditions)
        .expect("a route");
    assert_eq!(unbounded.estimated_arrival_at, SimTime::from_minutes(20));

    // Exact remaining minutes: consistent.
    assert_eq!(
        index.plan_route_with_bound(&request, &conditions, exact_bound()),
        Ok(unbounded.clone())
    );
    // The origin overestimates: its first relaxation sees the key fall (the
    // goal-directed search alone would find the same plan here; see
    // `a_detected_inconsistent_bound_falls_back_to_the_unbounded_plan` for
    // a bound where only the fallback gives it).
    let origin_high = bound_table(&[("a", 100)]);
    assert_eq!(
        index.plan_route_with_bound(&request, &conditions, origin_high),
        Ok(unbounded.clone())
    );
    // `b` overestimates and is never expanded before `d`: unseen, so the
    // search may return another route; it is still a route of the network.
    let hidden = index
        .plan_route_with_bound(&request, &conditions, bound_table(&[("b", 100)]))
        .expect("a route");
    assert_eq!(hidden.legs.first().map(|leg| &leg.from), Some(&node("a")));
    assert_eq!(hidden.legs.last().map(|leg| &leg.to), Some(&node("d")));
    assert!(
        hidden
            .legs
            .windows(2)
            .all(|pair| pair[0].to == pair[1].from)
    );
    assert!(hidden.estimated_arrival_at >= unbounded.estimated_arrival_at);
    assert_eq!(
        hidden.planning_snapshot_digest,
        unbounded.planning_snapshot_digest
    );

    let label_correcting = RoutingRequest {
        policy: RoutingPolicy {
            algorithm: RoutingAlgorithm::BoundedLabelCorrectingV1,
            ..RoutingPolicy::default()
        },
        ..request.clone()
    };
    assert_eq!(
        index.plan_route_with_bound(&label_correcting, &conditions, bound_table(&[("b", 100)])),
        index.plan_route_with_conditions(&label_correcting, &conditions)
    );

    let at_destination = RoutingRequest {
        origin: node("d"),
        ..request.clone()
    };
    assert_eq!(
        index.plan_route_with_bound(&at_destination, &conditions, bound_table(&[("d", 100)])),
        index.plan_route_with_conditions(&at_destination, &conditions)
    );

    let mid_connection = RoutingRequest {
        start: Some(RouteStart {
            connection: RoutingConnectionRef::new("a-c"),
            start_bp: 5_000,
        }),
        ..request.clone()
    };
    let planned = index.plan_route_with_conditions(&mid_connection, &conditions);
    assert_eq!(
        planned.as_ref().map(|plan| plan.legs[0].start_bp),
        Ok(5_000)
    );
    assert_eq!(
        index.plan_route_with_bound(&mid_connection, &conditions, exact_bound()),
        planned
    );

    let refused = RoutingRequest {
        destination: node("z"),
        ..request
    };
    assert_eq!(
        index.plan_route_with_bound(&refused, &conditions, exact_bound()),
        Err(RoutingError::UnknownDestination)
    );
}

fn exact_bound() -> impl Fn(&RoutingNodeRef) -> SimDuration + use<> {
    bound_table(&[("a", 20), ("b", 10), ("c", 30)])
}

fn leg_ids(plan: &RoutePlan) -> Vec<&str> {
    plan.legs
        .iter()
        .map(|leg| leg.connection.as_str())
        .collect()
}

/// CM Design's test (c): a deliberately inconsistent bound on a connection
/// the search relaxes is detected, and the answer is still the unbounded
/// plan.
///
/// On the diamond the bound a = 50, b = 100, c = 0 fails on `a → c` (key
/// 5 + 0 below the origin's 0 + 50). With the fallback the answer is
/// `a → b → d` at 20 minutes; the goal-directed search alone would pop `c`
/// (key 5) and then `d` (key 35) before `b` (key 110) and return
/// `a → c → d` at 35. On the acceptance network, three times the
/// straight-line distance is inconsistent wherever a route heads for its
/// destination, and every such request still gets the unbounded plan.
#[test]
fn a_detected_inconsistent_bound_falls_back_to_the_unbounded_plan() {
    let index = diamond();
    let conditions = EdgeConditionSet::default();
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    let unbounded = index
        .plan_route_with_conditions(&request, &conditions)
        .expect("a route");
    let bounded = index
        .plan_route_with_bound(
            &request,
            &conditions,
            bound_table(&[("a", 50), ("b", 100), ("c", 0)]),
        )
        .expect("a route");
    assert_eq!(leg_ids(&bounded), ["a-b", "b-d"]);
    assert_eq!(bounded.estimated_arrival_at, SimTime::from_minutes(20));
    assert_eq!(bounded, unbounded);

    let fixture = Fixture::generate();
    let mut stream = Stream(REQUEST_SEED ^ 0x0003_0000);
    let mut checked = 0;
    while checked < 20 {
        let request = fixture.random_request(&mut stream, false);
        let geodesic = fixture.bound_to(&request.destination);
        // Pairs at least three cells apart, so the route heads for the
        // destination on many connections.
        if geodesic(&request.origin) < SimDuration::minutes(3 * SPACING) {
            continue;
        }
        let tripled = |node: &RoutingNodeRef| SimDuration::minutes(3 * geodesic(node).as_minutes());
        assert_eq!(
            fixture
                .index
                .plan_route_with_bound(&request, &fixture.conditions, tripled),
            fixture
                .index
                .plan_route_with_conditions(&request, &fixture.conditions),
            "request {request:?}"
        );
        checked += 1;
    }
}

/// Ties on every scalar are broken by the legs, as in the unbounded search.
/// Two three-leg routes from `a` to `d` tie on arrival, risk, cost, and
/// transfers. Route P (`c1`, `c5`, `c6`, through `z1`, `z2`) is first leg by
/// leg from the origin; route Q (`c2`, `c3`, `c4`, through `b1`, `b2`) has
/// nodes that sort first, so the goal-directed search settles `b2` before
/// `z2`, offers Q to `d` first, and P must replace it. A "first offer wins"
/// tie-break returns Q and fails here. `reach` gives every node its plan's
/// arrival (a tie cannot move an arrival, since an extension depends only
/// on the label's scalars).
#[test]
fn ties_are_broken_by_the_legs_as_in_the_unbounded_search() {
    let tied_road = |id: &str, from: &str, to: &str| RoutingConnection {
        risk_per_mille: 1,
        ..road(id, from, to, 10)
    };
    let network = RoutingNetwork::new(
        "tie.v1",
        ["a", "b1", "b2", "d", "z1", "z2"]
            .into_iter()
            .map(|id| RoutingEndpoint {
                id: node(id),
                kind: RoutingEndpointKind::RelayStation,
            })
            .collect(),
        vec![
            tied_road("c1", "a", "z1"),
            tied_road("c5", "z1", "z2"),
            tied_road("c6", "z2", "d"),
            tied_road("c2", "a", "b1"),
            tied_road("c3", "b1", "b2"),
            tied_road("c4", "b2", "d"),
        ],
    )
    .expect("a valid network");
    let index = RoutingIndex::new(PlanningSnapshot {
        observer: "courier".to_owned(),
        observed_at: SimTime::EPOCH,
        valid_until: Some(SimTime::from_minutes(1_000)),
        knowledge_cut: "cut:1".to_owned(),
        topology_version: "tie.v1".to_owned(),
        timetable_version: None,
        network,
    })
    .expect("a valid snapshot");
    let conditions = EdgeConditionSet::default();
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    let unbounded = index
        .plan_route_with_conditions(&request, &conditions)
        .expect("a route");
    assert_eq!(leg_ids(&unbounded), ["c1", "c5", "c6"]);
    let hops = bound_table(&[("a", 30), ("b1", 20), ("z1", 20), ("b2", 10), ("z2", 10)]);
    assert_eq!(
        index.plan_route_with_bound(&request, &conditions, |_: &RoutingNodeRef| {
            SimDuration::ZERO
        }),
        Ok(unbounded.clone())
    );
    assert_eq!(
        index.plan_route_with_bound(&request, &conditions, hops),
        Ok(unbounded)
    );

    let reached = index
        .reach(
            &node("a"),
            SimTime::EPOCH,
            SimDuration::minutes(30),
            &request.policy,
            &conditions,
        )
        .expect("a reach");
    assert_eq!(
        reached.len(),
        6,
        "every node within 30 minutes: {reached:?}"
    );
    for (reached_node, arrival) in reached {
        let plan = index
            .plan_route_with_conditions(
                &request_to(&node("a"), &reached_node, SimTime::EPOCH, &request.policy),
                &conditions,
            )
            .expect("a route");
        assert_eq!(plan.estimated_arrival_at, arrival);
    }
}

/// The budget counts settled nodes (decision 5). On the diamond with the
/// exact bound and `max_expanded_nodes: 3`, the unbounded search pops `a`,
/// `c`, `b`, `d` and is refused at the fourth pop, while the goal-directed
/// search settles `a`, `b`, `d` and answers with the plan a large budget
/// gives; it never refuses where the unbounded search answers. `reach`
/// settles four nodes, so a budget of 3 refuses it and 4 does not.
///
/// A stale pop is not counted. On `a → b` 10, `a → c` 2, `c → b` 3,
/// `b → d` 10 with a zero bound, both searches pop `a`, `c`, `b` at 5, the
/// stale `b` at 10, then `d` at 15: four settled nodes in five pops. With
/// `max_expanded_nodes: 4` the unbounded search (which counts every pop) is
/// refused, while the goal-directed search and `reach` answer; either one
/// counting the stale pop would be refused too.
#[test]
fn the_budget_counts_settled_nodes() {
    let index = diamond();
    let conditions = EdgeConditionSet::default();
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    let unlimited = index
        .plan_route_with_conditions(&request, &conditions)
        .expect("a route");
    let tight = RoutingRequest {
        policy: RoutingPolicy {
            max_expanded_nodes: 3,
            ..RoutingPolicy::default()
        },
        ..request
    };
    assert_eq!(
        index.plan_route_with_conditions(&tight, &conditions),
        Err(RoutingError::ExpansionBudgetExceeded)
    );
    assert_eq!(
        index.plan_route_with_bound(&tight, &conditions, exact_bound()),
        Ok(unlimited)
    );

    let reach_with = |budget| {
        index.reach(
            &node("a"),
            SimTime::EPOCH,
            SimDuration::minutes(60),
            &RoutingPolicy {
                max_expanded_nodes: budget,
                ..RoutingPolicy::default()
            },
            &conditions,
        )
    };
    assert_eq!(reach_with(3), Err(RoutingError::ExpansionBudgetExceeded));
    assert_eq!(reach_with(4).map(|reached| reached.len()), Ok(4));

    let detour = four_stations(
        "detour.v1",
        vec![
            road("a-b", "a", "b", 10),
            road("a-c", "a", "c", 2),
            road("c-b", "c", "b", 3),
            road("b-d", "b", "d", 10),
        ],
    );
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    let unlimited = detour
        .plan_route_with_conditions(&request, &conditions)
        .expect("a route");
    assert_eq!(leg_ids(&unlimited), ["a-c", "c-b", "b-d"]);
    assert_eq!(unlimited.estimated_arrival_at, SimTime::from_minutes(15));
    let four = RoutingPolicy {
        max_expanded_nodes: 4,
        ..RoutingPolicy::default()
    };
    let tight = RoutingRequest {
        policy: four.clone(),
        ..request
    };
    assert_eq!(
        detour.plan_route_with_conditions(&tight, &conditions),
        Err(RoutingError::ExpansionBudgetExceeded)
    );
    assert_eq!(
        detour.plan_route_with_bound(&tight, &conditions, |_: &RoutingNodeRef| {
            SimDuration::ZERO
        }),
        Ok(unlimited)
    );
    assert_eq!(
        detour
            .reach(
                &node("a"),
                SimTime::EPOCH,
                SimDuration::minutes(60),
                &four,
                &conditions
            )
            .map(|reached| reached.len()),
        Ok(4)
    );
}

/// `reach` lists a node exactly when it is reached by the horizon's end
/// (inclusive), refuses an unknown origin, and reaches nothing under a
/// negative horizon.
#[test]
fn reach_lists_exactly_the_nodes_within_the_horizon() {
    let index = diamond();
    let conditions = EdgeConditionSet::default();
    let policy = RoutingPolicy::default();
    let at = |minutes| SimTime::from_minutes(minutes);
    assert_eq!(
        index.reach(
            &node("a"),
            at(0),
            SimDuration::minutes(19),
            &policy,
            &conditions
        ),
        Ok(vec![
            (node("a"), at(0)),
            (node("b"), at(10)),
            (node("c"), at(5))
        ])
    );
    assert_eq!(
        index.reach(
            &node("a"),
            at(0),
            SimDuration::minutes(20),
            &policy,
            &conditions
        ),
        Ok(vec![
            (node("a"), at(0)),
            (node("b"), at(10)),
            (node("c"), at(5)),
            (node("d"), at(20)),
        ])
    );
    assert_eq!(
        index.reach(
            &node("a"),
            at(0),
            SimDuration::minutes(-1),
            &policy,
            &conditions
        ),
        Ok(Vec::new())
    );
    assert_eq!(
        index.reach(
            &node("z"),
            at(0),
            SimDuration::minutes(60),
            &policy,
            &conditions
        ),
        Err(RoutingError::UnknownOrigin)
    );
}

/// The goal-directed queue pops in the unbounded order inside, at the edge
/// of, and past its 4,096-minute window, and after its cursor wraps (review
/// g123-perf r1, R1).
///
/// From `a`, the legs to `d` (risk 5) and to `x` (risk 0, then a free leg to
/// `d`) arrive at the same minute, and a dead end `w` one minute earlier. The
/// plan must go through `x`: on an equal key `x` has to leave the queue
/// before `d` by its lower risk, so a queue that pops equal keys by node id
/// (`d` sorts first) or in push order fails. With a zero bound the
/// gap places `w`, `d` and `x` in the least bucket and the window (gap 1),
/// all in the window (4,095), `w` in the window and `d`, `x` beyond it
/// (4,096: admitted while the floor steps), or all beyond it (4,097, 10,000:
/// the queue jumps to `w`, then admits `d` and `x`). A 4,000-minute first leg
/// makes the window's cursor wrap. With the exact bound `w` waits far beyond
/// the window and `d` and `x` share the floor.
#[test]
fn equal_and_distant_keys_leave_the_queue_in_the_unbounded_order() {
    let risky = |id: &str, from: &str, to: &str, minutes: i64, risk: u32| RoutingConnection {
        risk_per_mille: risk,
        ..road(id, from, to, minutes)
    };
    for prefix in [0, 4_000] {
        for gap in [1, 4_095, 4_096, 4_097, 10_000] {
            let network = RoutingNetwork::new(
                "window.v1",
                ["a", "d", "s", "w", "x"]
                    .into_iter()
                    .map(|id| RoutingEndpoint {
                        id: node(id),
                        kind: RoutingEndpointKind::RelayStation,
                    })
                    .collect(),
                vec![
                    risky("s-a", "s", "a", prefix, 0),
                    risky("a-d", "a", "d", gap, 5),
                    risky("a-w", "a", "w", gap - 1, 0),
                    risky("a-x", "a", "x", gap, 0),
                    risky("x-d", "x", "d", 0, 0),
                ],
            )
            .expect("a valid network");
            let index = RoutingIndex::new(PlanningSnapshot {
                observer: "courier".to_owned(),
                observed_at: SimTime::EPOCH,
                valid_until: None,
                knowledge_cut: "cut:1".to_owned(),
                topology_version: "window.v1".to_owned(),
                timetable_version: None,
                network,
            })
            .expect("a valid snapshot");
            let conditions = EdgeConditionSet::default();
            let request = RoutingRequest {
                origin: node("s"),
                destination: node("d"),
                departure_at: SimTime::EPOCH,
                policy: RoutingPolicy::default(),
                start: None,
            };
            let unbounded = index
                .plan_route_with_conditions(&request, &conditions)
                .expect("a route");
            assert_eq!(
                leg_ids(&unbounded),
                ["s-a", "a-x", "x-d"],
                "prefix {prefix} gap {gap}"
            );
            // Consistent: `w` is a dead end, so any bound there is a lower
            // bound.
            let exact = bound_table(&[("s", prefix + gap), ("a", gap), ("w", 1_000_000)]);
            let zero = |_: &RoutingNodeRef| SimDuration::ZERO;
            assert_eq!(
                index.plan_route_with_bound(&request, &conditions, zero),
                Ok(unbounded.clone()),
                "zero bound, prefix {prefix} gap {gap}"
            );
            assert_eq!(
                index.plan_route_with_bound(&request, &conditions, exact),
                Ok(unbounded),
                "exact bound, prefix {prefix} gap {gap}"
            );
        }
    }
}

/// A kept condition table serves only its own set (review g123-perf r1, R2).
///
/// On the diamond, set `slow` doubles `c-d` and set `closed` closes `a-b`,
/// both for the first 1,000 minutes. Each search relaxes three connections,
/// more than twice its one overlaid connection, so it builds its set's table
/// and the index keeps it. Under `closed` the plan is `a-c-d` at 35; reading
/// `slow`'s table instead would give `a-b-d` at 20. Alternating the sets, the
/// bounded plans and `reach` must match the unbounded plans every time.
#[test]
fn a_kept_condition_table_serves_only_its_own_set() {
    let index = diamond();
    let overlay = |id: &str, connection: &str, effect| EdgeConditionOverlay {
        id: EdgeConditionRef::new(id),
        connection: RoutingConnectionRef::new(connection),
        window_from: SimTime::EPOCH,
        window_until: SimTime::from_minutes(1_000),
        effect,
    };
    let slow = EdgeConditionSet::new(vec![overlay(
        "slow",
        "c-d",
        EdgeConditionEffect::Adjusted {
            duration_per_mille: 2_000,
            resource_cost_per_mille: 1_000,
            risk_per_mille: None,
        },
    )])
    .expect("valid overlays");
    let closed = EdgeConditionSet::new(vec![overlay("closed", "a-b", EdgeConditionEffect::Closed)])
        .expect("valid overlays");
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    for set in [&slow, &closed, &slow, &closed] {
        let unbounded = index.plan_route_with_conditions(&request, set);
        assert_eq!(
            index.plan_route_with_bound(&request, set, |_: &RoutingNodeRef| SimDuration::ZERO),
            unbounded
        );
        let reached = index
            .reach(
                &node("a"),
                SimTime::EPOCH,
                SimDuration::minutes(2_000),
                &request.policy,
                set,
            )
            .expect("a reach");
        assert_eq!(reached.len(), 4);
        for (reached_node, arrival) in reached {
            if reached_node == node("a") {
                assert_eq!(arrival, SimTime::EPOCH);
                continue;
            }
            let plan = index
                .plan_route_with_conditions(
                    &request_to(&node("a"), &reached_node, SimTime::EPOCH, &request.policy),
                    set,
                )
                .expect("a route");
            assert_eq!(plan.estimated_arrival_at, arrival);
        }
    }
    let slow_plan = index
        .plan_route_with_conditions(&request, &slow)
        .expect("a route");
    assert_eq!(leg_ids(&slow_plan), ["a-b", "b-d"]);
    let closed_plan = index
        .plan_route_with_conditions(&request, &closed)
        .expect("a route");
    assert_eq!(leg_ids(&closed_plan), ["a-c", "c-d"]);
    assert_eq!(closed_plan.estimated_arrival_at, SimTime::from_minutes(35));
}

/// A bound closure that panics part-way through a search leaves the index's
/// kept search buffers clean (review g123-perf r1, R8): the panic comes
/// after `b` already holds a label and a queue entry, and the next search on
/// the same index still returns the unbounded plan.
#[test]
fn a_panicking_bound_leaves_the_index_usable() {
    let index = diamond();
    let conditions = EdgeConditionSet::default();
    let request = RoutingRequest {
        origin: node("a"),
        destination: node("d"),
        departure_at: SimTime::EPOCH,
        policy: RoutingPolicy::default(),
        start: None,
    };
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        index.plan_route_with_bound(&request, &conditions, |id: &RoutingNodeRef| {
            assert_ne!(id.as_str(), "c", "the bound refuses c");
            SimDuration::ZERO
        })
    }));
    assert!(panicked.is_err());
    assert_eq!(
        index.plan_route_with_bound(&request, &conditions, exact_bound()),
        index.plan_route_with_conditions(&request, &conditions)
    );
}

fn percentile(sorted: &[Duration], per_cent: usize) -> Duration {
    sorted[(sorted.len() * per_cent / 100).min(sorted.len() - 1)]
}

/// The G-123 acceptance: 10,000 random bounded plans equal the unbounded
/// plans and run at most 0.5 ms p99, and one `reach` equals the plans to
/// every node. Prints p50 and p99 of both searches. Release only: the
/// unbounded plans alone take a debug build many minutes:
/// `cargo test --release -p canwu-routing --test gap_g123_routing_bound_and_reach -- --ignored --nocapture`.
#[test]
#[ignore = "release-only acceptance: 10,000 bounded plans at 0.5 ms p99 and a full reach"]
fn acceptance_ten_thousand_bounded_plans_and_a_full_reach() {
    const PLANS: usize = 10_000;
    let fixture = Fixture::generate();
    let mut stream = Stream(REQUEST_SEED ^ 0xACCE_7A4C_E000_0000);
    let requests = (0..PLANS)
        .map(|_| fixture.random_request(&mut stream, false))
        .collect::<Vec<_>>();
    let mut bounded_times = Vec::with_capacity(PLANS);
    let mut unbounded_times = Vec::with_capacity(PLANS);
    let mut planned = 0;
    for request in &requests {
        let bound = fixture.bound_to(&request.destination);
        let started = Instant::now();
        let bounded = fixture
            .index
            .plan_route_with_bound(request, &fixture.conditions, bound);
        bounded_times.push(started.elapsed());
        let started = Instant::now();
        let unbounded = fixture
            .index
            .plan_route_with_conditions(request, &fixture.conditions);
        unbounded_times.push(started.elapsed());
        assert_eq!(bounded, unbounded, "request {request:?}");
        planned += usize::from(unbounded.is_ok());
    }
    bounded_times.sort_unstable();
    unbounded_times.sort_unstable();
    let bounded_p99 = percentile(&bounded_times, 99);
    println!(
        "g123 plans: pairs={PLANS} planned={planned} bounded_p50_us={} bounded_p99_us={} unbounded_p50_us={} unbounded_p99_us={}",
        percentile(&bounded_times, 50).as_micros(),
        bounded_p99.as_micros(),
        percentile(&unbounded_times, 50).as_micros(),
        percentile(&unbounded_times, 99).as_micros(),
    );

    // The full reach is checked before the timing is asserted, so a missed
    // p99 still leaves the reach evidence.
    let origin = fixture.nodes[cell_of(24, 40)].clone();
    let departure_at = SimTime::from_minutes(600);
    let horizon = SimDuration::days(3);
    let started = Instant::now();
    let reached = fixture
        .index
        .reach(
            &origin,
            departure_at,
            horizon,
            &policy(),
            &fixture.conditions,
        )
        .expect("a reach");
    let reach_time = started.elapsed();
    let started = Instant::now();
    fixture.assert_reach_matches_plans(&origin, departure_at, horizon, &policy(), &reached, 1);
    println!(
        "g123 reach: listed={} of {} reach_us={} per_node_plans_ms={}",
        reached.len(),
        fixture.nodes.len(),
        reach_time.as_micros(),
        started.elapsed().as_millis(),
    );

    assert!(
        bounded_p99 <= Duration::from_micros(500),
        "bounded p99 {bounded_p99:?} is above 0.5 ms"
    );
}
