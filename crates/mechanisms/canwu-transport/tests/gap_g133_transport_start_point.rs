//! Downstream gap G-133: a transport execution whose first leg starts at a
//! point on its connection stands at that point from installation, never at
//! either node, until the leg arrives. A node endpoint keeps its bytes (a
//! bare id string), a start point anywhere but the first leg or at or beyond
//! the far end is refused, and a reroute that leaves mid-connection moves the
//! endpoint to its start point. A reroute that leaves a node moves the
//! endpoint to that node once the execution has stood on a connection, after
//! a failure mid-connection or after reaching a node and failing on a later
//! leg; a node-only execution keeps its endpoint.

use canwu_core::{EntityRef, PersonId};
use canwu_routing::{
    ConnectionPoint, LegStartRefusal, ROUTING_ALGORITHM_VERSION, RouteCost, RouteLeg, RoutePlace,
    RoutePlan, RoutingConnectionRef, RoutingNodeRef, TransferMode,
};
use canwu_time::SimTime;
use canwu_transport::{
    ItineraryRevision, ItineraryRevisionId, ItineraryRevisionReason, MovementInitiative,
    MovementOrder, MovementOrderError, MovementOrderId, MovementSubject, MovementSubjectRole,
    TransportError, TransportExecution, TransportExecutionId,
};
use serde_json::json;

fn leg(connection: &str, from: &str, to: &str, departs: i64, arrives: i64) -> RouteLeg {
    RouteLeg {
        connection: RoutingConnectionRef::new(connection),
        from: RoutingNodeRef::new(from),
        to: RoutingNodeRef::new(to),
        mode: TransferMode::Foot,
        planned_departure_at: SimTime::from_minutes(departs),
        planned_arrival_at: SimTime::from_minutes(arrives),
        start_bp: 0,
    }
}

fn plan(legs: Vec<RouteLeg>) -> RoutePlan {
    let first = legs.first().unwrap();
    let last = legs.last().unwrap();
    RoutePlan {
        algorithm_version: ROUTING_ALGORITHM_VERSION.to_owned(),
        policy_version: "fixture.policy.v1".to_owned(),
        planning_snapshot_digest: "fixture-snapshot".to_owned(),
        edge_conditions_digest: None,
        origin: first.from.clone(),
        destination: last.to.clone(),
        departure_at: first.planned_departure_at,
        estimated_arrival_at: last.planned_arrival_at,
        cost: RouteCost {
            estimated_arrival_at: last.planned_arrival_at,
            risk_per_mille: 0,
            resource_cost: 0,
            transfers: legs.len(),
        },
        digest: "fixture-route".to_owned(),
        legs,
    }
}

/// A force 5,761 basis points along `b-a` (4,239 from `a`) leaves for `a`,
/// then goes on to `c`.
fn retreat() -> RoutePlan {
    let mut first = leg("b-a", "b", "a", 0, 1_832);
    first.start_bp = 5_761;
    plan(vec![first, leg("a-c", "a", "c", 1_832, 1_932)])
}

fn initial(route: RoutePlan) -> ItineraryRevision {
    ItineraryRevision {
        id: ItineraryRevisionId(1),
        predecessor: None,
        plan: route,
        planned_at: SimTime::EPOCH,
        valid_from: SimTime::EPOCH,
        reason: ItineraryRevisionReason::Initial,
        superseded_at: None,
        evidence: Vec::new(),
    }
}

fn point(connection: &str, bp: u32) -> RoutePlace {
    RoutePlace::OnConnection(ConnectionPoint {
        connection: RoutingConnectionRef::new(connection),
        bp,
    })
}

#[test]
fn gap_g133_execution_stands_at_its_start_point_until_the_leg_arrives() {
    let mut execution = TransportExecution::new(TransportExecutionId(1), None);
    execution
        .install_initial_itinerary(initial(retreat()))
        .unwrap();
    assert_eq!(execution.current_endpoint, Some(point("b-a", 5_761)));
    assert_eq!(
        serde_json::to_value(&execution).unwrap()["current_endpoint"],
        json!({ "connection": "b-a", "bp": 5_761 })
    );
    execution.start_current_leg(SimTime::EPOCH).unwrap();
    assert_eq!(execution.current_endpoint, Some(point("b-a", 5_761)));

    // The record round-trips exactly through JSON, point and all, and a
    // point with an unknown field is read as neither shape.
    let encoded = serde_json::to_string(&execution).unwrap();
    let decoded: TransportExecution = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, execution);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);
    assert!(
        serde_json::from_value::<RoutePlace>(json!({ "connection": "b-a", "bp": 1, "x": 0 }))
            .is_err()
    );

    // Arriving at the leg's node ends the point.
    assert_eq!(
        execution.complete_current_leg(SimTime::from_minutes(1_832), "a".to_owned()),
        Ok(false)
    );
    assert_eq!(
        execution.current_endpoint,
        Some(RoutePlace::Node(RoutingNodeRef::new("a")))
    );
}

#[test]
fn gap_g133_node_endpoints_keep_their_bytes() {
    let mut execution = TransportExecution::new(TransportExecutionId(2), None);
    execution
        .install_initial_itinerary(initial(plan(vec![leg("a-b", "a", "b", 0, 10)])))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&execution).unwrap()["current_endpoint"],
        json!("a")
    );
    execution.start_current_leg(SimTime::EPOCH).unwrap();
    execution
        .settle_arrival(SimTime::from_minutes(10), "b".to_owned())
        .unwrap();
    assert_eq!(
        execution.current_endpoint,
        Some(RoutePlace::Node(RoutingNodeRef::new("b")))
    );
    assert_eq!(
        serde_json::to_value(&execution).unwrap()["current_endpoint"],
        json!("b")
    );
    // An endpoint written as a bare id, as before, reads as a node.
    assert_eq!(
        serde_json::from_value::<RoutePlace>(json!("b")).unwrap(),
        RoutePlace::Node(RoutingNodeRef::new("b"))
    );

    // A start-point leg arrives at its node like any other.
    let mut execution = TransportExecution::new(TransportExecutionId(3), None);
    let mut only = leg("b-a", "b", "a", 0, 1_832);
    only.start_bp = 5_761;
    execution
        .install_initial_itinerary(initial(plan(vec![only])))
        .unwrap();
    execution.start_current_leg(SimTime::EPOCH).unwrap();
    execution
        .settle_arrival(SimTime::from_minutes(1_832), "a".to_owned())
        .unwrap();
    assert_eq!(
        serde_json::to_value(&execution).unwrap()["current_endpoint"],
        json!("a")
    );
}

#[test]
fn gap_g133_refused_start_points() {
    let mut at_far_end = retreat();
    at_far_end.legs[0].start_bp = 10_000;
    let mut beyond = retreat();
    beyond.legs[0].start_bp = 10_001;
    let mut later = retreat();
    later.legs[1].start_bp = 1;
    for (route, refusal) in [
        (at_far_end, LegStartRefusal::EmptyLeg),
        (beyond, LegStartRefusal::OutOfRange),
        (later, LegStartRefusal::NotFirstLeg),
    ] {
        let mut execution = TransportExecution::new(TransportExecutionId(4), None);
        assert_eq!(
            execution.install_initial_itinerary(initial(route.clone())),
            Err(TransportError::LegStart(refusal))
        );
        assert_eq!(execution.current_endpoint, None);
        let order = MovementOrder {
            id: MovementOrderId(4),
            subjects: vec![MovementSubject {
                entity: EntityRef::Person(PersonId::new(1)),
                role: MovementSubjectRole::MovablePrincipal,
                quantity: None,
                expected_custody: None,
            }],
            origin: route.origin.clone(),
            destination: route.destination.clone(),
            plan: route.clone(),
            initiative: MovementInitiative::SelfDirected,
            ordered_at: SimTime::EPOCH,
            expected_position_revision: 1,
        };
        assert_eq!(order.validate(), Err(MovementOrderError::LegStart(refusal)));
        // A reroute to the same plan is refused too.
        let mut execution = TransportExecution::new(TransportExecutionId(5), None);
        execution
            .install_initial_itinerary(initial(plan(vec![leg("a-c", "a", "c", 0, 100)])))
            .unwrap();
        let mut revision = initial(route);
        revision.id = ItineraryRevisionId(2);
        revision.predecessor = Some(ItineraryRevisionId(1));
        assert_eq!(
            execution.reroute(revision, SimTime::EPOCH),
            Err(TransportError::LegStart(refusal))
        );
        assert_eq!(execution.revisions.len(), 1);
    }
}

#[test]
fn gap_g133_reroute_that_leaves_mid_connection_moves_the_endpoint() {
    let mut execution = TransportExecution::new(TransportExecutionId(6), None);
    execution
        .install_initial_itinerary(initial(retreat()))
        .unwrap();
    execution.start_current_leg(SimTime::EPOCH).unwrap();
    execution
        .fail_current_leg("ambushed".to_owned(), SimTime::from_minutes(916))
        .unwrap();
    // A failed leg leaves the endpoint where the itinerary started.
    assert_eq!(execution.current_endpoint, Some(point("b-a", 5_761)));
    let mut back = leg("a-b", "a", "b", 916, 916 + 3_405);
    back.start_bp = 2_120;
    let revision = ItineraryRevision {
        id: ItineraryRevisionId(2),
        predecessor: Some(ItineraryRevisionId(1)),
        plan: plan(vec![back]),
        planned_at: SimTime::from_minutes(916),
        valid_from: SimTime::from_minutes(916),
        reason: ItineraryRevisionReason::Recovery {
            explanation: "fall back".to_owned(),
        },
        superseded_at: None,
        evidence: Vec::new(),
    };
    execution
        .reroute(revision, SimTime::from_minutes(916))
        .unwrap();
    assert_eq!(execution.current_endpoint, Some(point("a-b", 2_120)));
}

/// After a failure mid-connection, a reroute whose first leg leaves a node
/// moves the endpoint to that node; a node endpoint is left as it was by a
/// node-start reroute, as before.
#[test]
fn gap_g133_node_start_reroute_after_a_failure_mid_connection_moves_the_endpoint() {
    let mut execution = TransportExecution::new(TransportExecutionId(7), None);
    execution
        .install_initial_itinerary(initial(retreat()))
        .unwrap();
    execution.start_current_leg(SimTime::EPOCH).unwrap();
    execution
        .fail_current_leg("ambushed".to_owned(), SimTime::from_minutes(916))
        .unwrap();
    let from_a = |id: u64, at: i64| ItineraryRevision {
        id: ItineraryRevisionId(id),
        predecessor: Some(ItineraryRevisionId(id - 1)),
        plan: plan(vec![leg("a-c", "a", "c", at, at + 100)]),
        planned_at: SimTime::from_minutes(at),
        valid_from: SimTime::from_minutes(at),
        reason: ItineraryRevisionReason::Recovery {
            explanation: "fall back".to_owned(),
        },
        superseded_at: None,
        evidence: Vec::new(),
    };
    execution
        .reroute(from_a(2, 916), SimTime::from_minutes(916))
        .unwrap();
    assert_eq!(
        execution.current_endpoint,
        Some(RoutePlace::Node(RoutingNodeRef::new("a")))
    );
    assert_eq!(
        serde_json::to_value(&execution).unwrap()["current_endpoint"],
        json!("a")
    );

    // An execution that stands at a node keeps its endpoint through a
    // node-start reroute, so node-only records keep their bytes.
    let mut execution = TransportExecution::new(TransportExecutionId(8), None);
    execution
        .install_initial_itinerary(initial(plan(vec![leg("b-c", "b", "c", 0, 200)])))
        .unwrap();
    execution
        .reroute(from_a(2, 10), SimTime::from_minutes(10))
        .unwrap();
    assert_eq!(
        execution.current_endpoint,
        Some(RoutePlace::Node(RoutingNodeRef::new("b")))
    );
}

/// An execution that started mid-connection, reached a node, and failed on a
/// later leg stands at the start node of a reroute that leaves another node,
/// as its reports do: it has stood on a connection, so the node it leaves
/// from replaces the node it reached.
#[test]
fn gap_g133_node_start_reroute_after_an_arrival_moves_the_endpoint() {
    let mut execution = TransportExecution::new(TransportExecutionId(9), None);
    execution
        .install_initial_itinerary(initial(retreat()))
        .unwrap();
    execution.start_current_leg(SimTime::EPOCH).unwrap();
    assert_eq!(
        execution.complete_current_leg(SimTime::from_minutes(1_832), "a".to_owned()),
        Ok(false)
    );
    execution
        .start_current_leg(SimTime::from_minutes(1_832))
        .unwrap();
    execution
        .fail_current_leg("ambushed".to_owned(), SimTime::from_minutes(1_870))
        .unwrap();
    assert_eq!(
        execution.current_endpoint,
        Some(RoutePlace::Node(RoutingNodeRef::new("a")))
    );
    execution
        .reroute(
            ItineraryRevision {
                id: ItineraryRevisionId(2),
                predecessor: Some(ItineraryRevisionId(1)),
                plan: plan(vec![leg("b-c", "b", "c", 1_900, 2_100)]),
                planned_at: SimTime::from_minutes(1_870),
                valid_from: SimTime::from_minutes(1_870),
                reason: ItineraryRevisionReason::Recovery {
                    explanation: "fall back".to_owned(),
                },
                superseded_at: None,
                evidence: Vec::new(),
            },
            SimTime::from_minutes(1_870),
        )
        .unwrap();
    assert_eq!(
        execution.current_endpoint,
        Some(RoutePlace::Node(RoutingNodeRef::new("b")))
    );
    assert_eq!(
        serde_json::to_value(&execution).unwrap()["current_endpoint"],
        json!("b")
    );
}
