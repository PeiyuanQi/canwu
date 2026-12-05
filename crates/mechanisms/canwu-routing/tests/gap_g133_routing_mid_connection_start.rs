//! Downstream gap G-133: a route that starts at a point on its first
//! connection.
//!
//! The planner prorates the first leg once, from the connection's full
//! (condition-adjusted) minutes: `ceil(minutes × (10,000 − start_bp) /
//! 10,000)`, and every later leg follows from that leg's arrival. A request
//! without a start plans exactly as before: no `start_bp` on the wire, the
//! same digest and cache key; a start at 0 is no start at all, whatever
//! connection it names. A start at the far end, beyond it, on a connection
//! that does not leave the origin, or on an unknown connection is refused
//! with its own typed error. Progress along a leg floors.

use canwu_routing::{
    CONNECTION_BASIS_POINTS, ConnectionPoint, EdgeConditionEffect, EdgeConditionOverlay,
    EdgeConditionRef, EdgeConditionSet, InvalidRouteStart, LegStartRefusal, PlanningSnapshot,
    RouteLeg, RoutePlace, RouteStart, RoutingAlgorithm, RoutingCache, RoutingConnection,
    RoutingConnectionRef, RoutingEndpoint, RoutingEndpointKind, RoutingError, RoutingIndex,
    RoutingNetwork, RoutingNodeRef, RoutingPolicy, RoutingRequest, TransferMode, TraversalModel,
    check_leg_starts, plan_route, point_on_leg, prorated_leg_duration,
};
use canwu_time::{SimDuration, SimTime};

/// The road between `a` and `b` takes this many minutes either way.
const ROAD_MINUTES: i64 = 4_321;

fn minutes(value: i64) -> SimTime {
    SimTime::from_minutes(value)
}

fn road(id: &str, from: &str, to: &str, duration: i64) -> RoutingConnection {
    RoutingConnection {
        id: RoutingConnectionRef::new(id),
        from: RoutingNodeRef::new(from),
        to: RoutingNodeRef::new(to),
        mode: TransferMode::Foot,
        traversal: TraversalModel::Fixed {
            duration: SimDuration::minutes(duration),
        },
        available_from: None,
        available_until: None,
        risk_per_mille: 5,
        resource_cost: 10,
    }
}

/// `a` and `b` joined both ways by one road, and `a` to `c` by a short one.
fn snapshot() -> PlanningSnapshot {
    let network = RoutingNetwork::new(
        "roads.v1",
        ["a", "b", "c"]
            .into_iter()
            .map(|id| RoutingEndpoint {
                id: RoutingNodeRef::new(id),
                kind: RoutingEndpointKind::Settlement,
            })
            .collect(),
        vec![
            road("a-b", "a", "b", ROAD_MINUTES),
            road("b-a", "b", "a", ROAD_MINUTES),
            road("a-c", "a", "c", 100),
        ],
    )
    .unwrap();
    PlanningSnapshot {
        observer: "planner".to_owned(),
        observed_at: SimTime::EPOCH,
        valid_until: None,
        knowledge_cut: "cut:1".to_owned(),
        topology_version: "roads.v1".to_owned(),
        timetable_version: None,
        network,
    }
}

fn request(origin: &str, destination: &str, start: Option<(&str, u32)>) -> RoutingRequest {
    RoutingRequest {
        origin: RoutingNodeRef::new(origin),
        destination: RoutingNodeRef::new(destination),
        departure_at: minutes(10),
        policy: RoutingPolicy::default(),
        start: start.map(|(connection, start_bp)| RouteStart {
            connection: RoutingConnectionRef::new(connection),
            start_bp,
        }),
    }
}

/// The acceptance case: a traveller 4,239 basis points from `a` on the road
/// (5,761 in the reversed connection's frame) leaves for `a` and beyond. The
/// first leg takes the prorated minutes, rounded up, and the next leg leaves
/// when it arrives.
#[test]
fn gap_g133_first_leg_is_prorated_once_and_later_legs_follow() {
    let snapshot = snapshot();
    let expected = (ROAD_MINUTES * 4_239).div_euclid(10_000) + 1;
    assert_eq!(expected, 1_832, "4,321 × 4,239 / 10,000 = 1,831.67, up");
    for algorithm in [
        RoutingAlgorithm::FifoDijkstraV1,
        RoutingAlgorithm::BoundedLabelCorrectingV1,
    ] {
        let mut request = request("b", "c", Some(("b-a", 5_761)));
        request.policy.algorithm = algorithm;
        let plan = plan_route(&snapshot, &request).unwrap();
        assert_eq!(plan.origin, RoutingNodeRef::new("b"));
        let legs = plan
            .legs
            .iter()
            .map(|leg| {
                (
                    leg.connection.as_str(),
                    leg.start_bp,
                    leg.planned_departure_at,
                    leg.planned_arrival_at,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            legs,
            vec![
                ("b-a", 5_761, minutes(10), minutes(10 + expected)),
                ("a-c", 0, minutes(10 + expected), minutes(110 + expected)),
            ]
        );
        assert_eq!(plan.estimated_arrival_at, minutes(110 + expected));
        assert_eq!(
            plan.legs[0].start_place(),
            RoutePlace::OnConnection(ConnectionPoint {
                connection: RoutingConnectionRef::new("b-a"),
                bp: 5_761,
            })
        );
        assert_eq!(
            plan.legs[1].start_place(),
            RoutePlace::Node(RoutingNodeRef::new("a"))
        );
        // The start point is on the wire and in the digest.
        let leg = serde_json::to_value(&plan.legs[0]).unwrap();
        assert_eq!(leg["start_bp"], 5_761);
        assert!(
            serde_json::to_value(&plan.legs[1])
                .unwrap()
                .get("start_bp")
                .is_none()
        );
        // A compiled index plans the same, digest included.
        let index = RoutingIndex::new(snapshot.clone()).unwrap();
        assert_eq!(index.plan_route(&request).unwrap(), plan);
    }
    // The start leg alone reaches the destination.
    let plan = plan_route(&snapshot, &request("b", "a", Some(("b-a", 5_761)))).unwrap();
    assert_eq!(plan.legs.len(), 1);
    assert_eq!(plan.estimated_arrival_at, minutes(10 + 1_832));
}

/// An edge condition adjusts the connection's full minutes first; the start
/// prorates the adjusted minutes once.
#[test]
fn gap_g133_start_prorates_the_condition_adjusted_minutes() {
    let conditions = EdgeConditionSet::new(vec![EdgeConditionOverlay {
        id: EdgeConditionRef::new("mud"),
        connection: RoutingConnectionRef::new("b-a"),
        window_from: minutes(0),
        window_until: minutes(100),
        effect: EdgeConditionEffect::Adjusted {
            duration_per_mille: 1_500,
            resource_cost_per_mille: 1_000,
            risk_per_mille: None,
        },
    }])
    .unwrap();
    let index = RoutingIndex::new(snapshot()).unwrap();
    let plan = index
        .plan_route_with_conditions(&request("b", "a", Some(("b-a", 5_761))), &conditions)
        .unwrap();
    // ceil(4,321 × 1.5) = 6,482; ceil(6,482 × 4,239 / 10,000) = 2,748.
    assert_eq!(
        plan.legs[0]
            .planned_arrival_at
            .checked_sub(plan.legs[0].planned_departure_at),
        Some(SimDuration::minutes(2_748))
    );
}

/// A request without a start plans the bytes it planned before the start
/// existed, and a start at 0 is exactly no start: the same plan and cache
/// key, even when it names a connection the route would not take, or one
/// the network does not hold.
#[test]
fn gap_g133_start_zero_is_no_start() {
    let snapshot = snapshot();
    let index = RoutingIndex::new(snapshot.clone()).unwrap();
    let plain = plan_route(&snapshot, &request("a", "b", None)).unwrap();
    for named in ["a-b", "a-c", "b-a", "nowhere"] {
        let at_zero = request("a", "b", Some((named, 0)));
        assert_eq!(plan_route(&snapshot, &at_zero).unwrap(), plain, "{named}");
        assert_eq!(index.plan_route(&at_zero).unwrap(), plain, "{named}");
        assert_eq!(
            RoutingCache::key(&snapshot, &at_zero),
            RoutingCache::key(&snapshot, &request("a", "b", None)),
            "{named}"
        );
        assert_eq!(
            RoutingCache::index_key(&index, None, &at_zero),
            RoutingCache::index_key(&index, None, &request("a", "b", None)),
            "{named}"
        );
        assert_eq!(at_zero.effective_start(), None);
    }
    assert_eq!(plain.legs.len(), 1);
    assert_eq!(plain.legs[0].connection.as_str(), "a-b");
    let leg = serde_json::to_value(&plain.legs[0]).unwrap();
    let mut keys = leg.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    keys.sort();
    assert_eq!(
        keys,
        [
            "connection",
            "from",
            "mode",
            "planned_arrival_at",
            "planned_departure_at",
            "to"
        ]
    );
    // A leg written without the field reads as an ordinary leg and writes
    // back without it.
    let decoded: RouteLeg = serde_json::from_value(leg.clone()).unwrap();
    assert_eq!(decoded.start_bp, 0);
    assert_eq!(serde_json::to_value(&decoded).unwrap(), leg);
    // A request written without `start` has the cache key it had.
    let text = serde_json::to_value(request("a", "b", None)).unwrap();
    assert!(text.get("start").is_none());
    let decoded: RoutingRequest = serde_json::from_value(text).unwrap();
    assert_eq!(
        RoutingCache::key(&snapshot, &decoded),
        RoutingCache::key(&snapshot, &request("a", "b", None))
    );
    assert_ne!(
        RoutingCache::key(&snapshot, &request("b", "a", Some(("b-a", 5_761)))),
        RoutingCache::key(&snapshot, &request("b", "a", None))
    );
}

/// Every refused start is its own error, and no plan is made.
#[test]
fn gap_g133_refused_starts() {
    let snapshot = snapshot();
    for (start, expected) in [
        (
            ("b-a", CONNECTION_BASIS_POINTS),
            RoutingError::StartRefused(LegStartRefusal::EmptyLeg),
        ),
        (
            ("b-a", CONNECTION_BASIS_POINTS + 1),
            RoutingError::StartRefused(LegStartRefusal::OutOfRange),
        ),
    ] {
        assert_eq!(
            plan_route(&snapshot, &request("b", "a", Some(start))),
            Err(expected)
        );
    }
    assert_eq!(
        plan_route(&snapshot, &request("b", "a", Some(("a-b", 10)))),
        Err(RoutingError::InvalidStart(
            InvalidRouteStart::NotFromOrigin(RoutingConnectionRef::new("a-b"))
        ))
    );
    assert_eq!(
        plan_route(&snapshot, &request("b", "a", Some(("b-z", 10)))),
        Err(RoutingError::InvalidStart(
            InvalidRouteStart::UnknownConnection(RoutingConnectionRef::new("b-z"))
        ))
    );
    // A plan whose later leg starts mid-connection is refused by the check
    // every executor applies.
    let mut plan = plan_route(&snapshot, &request("b", "c", Some(("b-a", 5_761)))).unwrap();
    assert_eq!(check_leg_starts(&plan.legs), Ok(()));
    plan.legs[1].start_bp = 1;
    assert_eq!(
        check_leg_starts(&plan.legs),
        Err(LegStartRefusal::NotFirstLeg)
    );
    plan.legs[0].start_bp = CONNECTION_BASIS_POINTS;
    assert_eq!(check_leg_starts(&plan.legs), Err(LegStartRefusal::EmptyLeg));
}

/// The proration is exact integer arithmetic at any size, and progress along
/// a leg floors from its start point and never passes the far node.
#[test]
fn gap_g133_proration_and_progress_rounding() {
    let huge = SimDuration::minutes(i64::MAX);
    assert_eq!(
        prorated_leg_duration(huge, 1),
        Some(SimDuration::minutes(
            i64::try_from((u128::from(i64::MAX.unsigned_abs()) * 9_999).div_ceil(10_000)).unwrap()
        ))
    );
    assert_eq!(
        prorated_leg_duration(huge, 0),
        Some(huge),
        "no start keeps the full minutes"
    );
    assert_eq!(
        prorated_leg_duration(SimDuration::minutes(1), 9_999),
        Some(SimDuration::minutes(1)),
        "a part-minute rounds up"
    );
    assert_eq!(prorated_leg_duration(SimDuration::minutes(1), 10_000), None);
    assert_eq!(prorated_leg_duration(SimDuration::minutes(-1), 0), None);

    let leg = SimDuration::minutes(1_832);
    let at = |elapsed: i64| point_on_leg(5_761, leg, SimDuration::minutes(elapsed));
    assert_eq!(at(0), 5_761);
    // 4,239 × 1 / 1,832 = 2.31, down; 4,239 × 916 / 1,832 = 2,119.5, down.
    assert_eq!(at(1), 5_763);
    assert_eq!(at(916), 7_880);
    assert_eq!(at(1_831), 9_997);
    assert_eq!(at(1_832), 10_000);
    assert_eq!(at(5_000), 10_000, "never past the far node");
    assert_eq!(at(-5), 5_761, "never before the start point");
    assert_eq!(
        point_on_leg(0, SimDuration::ZERO, SimDuration::ZERO),
        10_000
    );
}
