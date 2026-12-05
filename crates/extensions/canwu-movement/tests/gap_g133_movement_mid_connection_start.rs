//! Public-API fixture for downstream gap G-133: a movement whose first leg
//! starts at a point on its connection.
//!
//! A force stands 4,239 basis points from `a` on the road between `a` and
//! `b`, which is 5,761 in the frame of the reversed connection `b-a`. It
//! leaves for `a` on `b-a` from that point; the planner prorates the leg once
//! (4,321 minutes × 4,239 / 10,000, up: 1,832). From admission the
//! execution's endpoint, the report's `origin` and `last_known_endpoint`, and
//! the leg's `from` read the point, never `b`; on arrival the endpoint is `a`
//! while `origin` keeps the point. A start at 0 keeps every byte and hash; a
//! start at the far end, beyond it, or on a later leg is a recorded refusal
//! that leaves the boundary standing; a reroute after a failure mid-leg
//! leaves from the point the leg reached (floor progress), in the reversed
//! connection's frame too, at the same instant as the failure; a reroute
//! that leaves a node after a failure mid-connection stands at that node. A
//! `DelayLeg` under way freezes the leg at its present point until the hold
//! ends, after which it walks the minutes it had left (also on an ordinary
//! leg); a later hold keeps the frozen point; a hold once the leg reached
//! its node holds it at the node, when an incident queued for the arrival's
//! instant sets it (a command for that instant acts after the arrival); a
//! departure hold keeps its bytes. A movement that started mid-connection,
//! reached a node, and failed on a later leg stands at the node a reroute
//! leaves from. A tampered start point, endpoint, frozen point, or stopped
//! point is refused on restore with the typed error. Save/load,
//! continuation, and exact replay are exact, a stopped point included.

#![allow(clippy::too_many_lines)]

use canwu_api::{
    Canwu, CanwuError, CanwuRun, CommandAttemptOutcome, CommandEnvelope, CommandRequest,
    CommandRequestId, CompactedCanwu, ConnectionPoint, DomainRecord, DomainRecordClass,
    DomainRecordKind, DomainRecordLifecycle, DomainRecordRef, DomainRecordSchema, DomainRecordType,
    DomainRecordVersionRef, DomainRecordVersionSource, DomainValueKindClass, EntityRef, ErrorCode,
    Issuer, ItineraryRevision, ItineraryRevisionId, ItineraryRevisionReason, KnowledgeHistoryView,
    KnowledgeHolderRef, KnowledgeQuery, LegExecutionId, MAX_KNOWLEDGE_PAGE_SIZE,
    MovementInitiative, MovementOrder, MovementOrderId, MovementSubject, MovementSubjectRole,
    PayloadSchema, PersonId, PlanningSnapshot, PluginRegistrar, RoutePlace, RoutePlan, RouteStart,
    RoutingConnection, RoutingConnectionRef, RoutingEndpoint, RoutingEndpointKind, RoutingNetwork,
    RoutingNodeRef, RoutingPolicy, RoutingRequest, Scenario, SimDuration, SimTime,
    SimulationPlugin, TransferMode, TransportExecutionId, TransportExecutionState, TraversalModel,
    plan_route,
};
use canwu_movement::{
    MovementCommandV1, MovementErrorCode, MovementIncidentV1, MovementLegDueKind,
    MovementLegHoldV1, MovementOperation, MovementOperationDisposition, MovementOperationOutcomeV1,
    MovementOperationScopeV1, MovementOrderRequestV1, MovementPhaseV1, MovementPlugin,
    MovementRemoteObserverV1, MovementReportV1, MovementState, movement_command,
    movement_incident_ingress, movement_report_knowledge_schema_id, movement_state,
};
use serde_json::Map;
use serde_json::{Value, json};

/// The road between `a` and `b` takes this many minutes either way.
const ROAD: i64 = 4_321;
/// The road's minutes from 5,761 on `b-a` (4,239 of them) to `a`, up.
const LEG: i64 = 1_832;
/// When the retreat is planned to leave.
const DEPART: i64 = 10;

fn t(minutes: i64) -> SimTime {
    SimTime::from_minutes(minutes)
}

fn holder(person: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(person))
}

fn node(id: &str) -> RoutePlace {
    RoutePlace::Node(RoutingNodeRef::new(id))
}

fn point(connection: &str, bp: u32) -> RoutePlace {
    RoutePlace::OnConnection(ConnectionPoint {
        connection: RoutingConnectionRef::new(connection),
        bp,
    })
}

fn road(id: &str, from: &str, to: &str, minutes: i64) -> RoutingConnection {
    RoutingConnection {
        id: RoutingConnectionRef::new(id),
        from: RoutingNodeRef::new(from),
        to: RoutingNodeRef::new(to),
        mode: TransferMode::Foot,
        traversal: TraversalModel::Fixed {
            duration: SimDuration::minutes(minutes),
        },
        available_from: None,
        available_until: None,
        risk_per_mille: 0,
        resource_cost: 0,
    }
}

/// `a` and `b` joined both ways by the long road; `a` to `c` and `b` to `c`
/// by short ones.
fn snapshot() -> PlanningSnapshot {
    PlanningSnapshot {
        observer: "planner".to_owned(),
        observed_at: SimTime::EPOCH,
        valid_until: None,
        knowledge_cut: "cut:1".to_owned(),
        topology_version: "roads.v1".to_owned(),
        timetable_version: None,
        network: RoutingNetwork::new(
            "roads.v1",
            ["a", "b", "c"]
                .into_iter()
                .map(|id| RoutingEndpoint {
                    id: RoutingNodeRef::new(id),
                    kind: RoutingEndpointKind::MilitaryPosition,
                })
                .collect(),
            vec![
                road("a-b", "a", "b", ROAD),
                road("b-a", "b", "a", ROAD),
                road("a-c", "a", "c", 100),
                road("b-c", "b", "c", 200),
            ],
        )
        .unwrap(),
    }
}

/// A plan from `origin` to `destination` leaving at `at`, optionally from a
/// point on a connection that leaves `origin`. The planner, not the host,
/// prorates the first leg: the network holds the road's full minutes.
fn plan(origin: &str, destination: &str, start: Option<(&str, u32)>, at: i64) -> RoutePlan {
    plan_route(
        &snapshot(),
        &RoutingRequest {
            origin: RoutingNodeRef::new(origin),
            destination: RoutingNodeRef::new(destination),
            departure_at: t(at),
            policy: RoutingPolicy::default(),
            start: start.map(|(connection, start_bp)| RouteStart {
                connection: RoutingConnectionRef::new(connection),
                start_bp,
            }),
        },
    )
    .unwrap()
}

/// Person 1 moves itself along `route`; person 3 watches thirty minutes late.
fn order(id: u64, route: RoutePlan) -> MovementOperation {
    MovementOperation::Order(MovementOrderRequestV1 {
        execution: TransportExecutionId(id),
        order: MovementOrder {
            id: MovementOrderId(id),
            subjects: vec![MovementSubject {
                entity: EntityRef::Person(PersonId::new(1)),
                role: MovementSubjectRole::MovablePrincipal,
                quantity: None,
                expected_custody: None,
            }],
            origin: route.origin.clone(),
            destination: route.destination.clone(),
            plan: route,
            initiative: MovementInitiative::SelfDirected,
            ordered_at: t(0),
            expected_position_revision: 1,
        },
        delivery_attempt: None,
        operator: None,
        remote_observers: vec![MovementRemoteObserverV1 {
            holder: holder(3),
            delay: SimDuration::minutes(30),
        }],
        authority_basis: None,
    })
}

fn reroute(execution: u64, revision: u64, route: RoutePlan, at: SimTime) -> MovementOperation {
    MovementOperation::Reroute {
        execution: TransportExecutionId(execution),
        revision: ItineraryRevision {
            id: ItineraryRevisionId(revision),
            predecessor: Some(ItineraryRevisionId(revision - 1)),
            plan: route,
            planned_at: at,
            valid_from: at,
            reason: ItineraryRevisionReason::Recovery {
                explanation: "fall back".to_owned(),
            },
            superseded_at: None,
            evidence: Vec::new(),
        },
    }
}

fn delay(execution: u64, leg: u64, until: i64) -> MovementOperation {
    MovementOperation::DelayLeg {
        execution: TransportExecutionId(execution),
        leg: LegExecutionId(leg),
        until: t(until),
        reason: "river in flood".to_owned(),
        retime_later_legs: false,
    }
}

fn scenario() -> Scenario {
    Scenario::new(
        t(0),
        (1..=3)
            .map(|person| EntityRef::Person(PersonId::new(person)))
            .collect(),
    )
}

const WORLD: &str = "test.world";
const WORLD_PLUGIN: &str = "test-world";

/// An application record a movement incident cites as its evidence.
struct Incident;

impl DomainRecordType for Incident {
    type Payload = Value;
    type Class = DomainValueKindClass;
    const NAMESPACE: &'static str = WORLD;
    const NAME: &'static str = "incident";
}

/// Owner of the incident record.
struct WorldPlugin;

impl SimulationPlugin for WorldPlugin {
    fn name(&self) -> &'static str {
        WORLD_PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000c3"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::for_record::<Incident>();
        schema.payload_schema = PayloadSchema::Any;
        registrar.register_record_schema(schema)
    }
}

/// The movement plugin reading incident evidence.
fn incident_movement() -> MovementPlugin {
    MovementPlugin::new([DomainRecordKind::for_type::<Incident>()])
}

/// The scenario with the flood incident the hold cites.
fn incident_scenario() -> Scenario {
    scenario().with_domain_records(vec![DomainRecord {
        reference: DomainRecordRef::new(WORLD, "incident", "flood-1"),
        owner: WORLD_PLUGIN.to_owned(),
        class: DomainRecordClass::Record,
        version: 1,
        lifecycle: DomainRecordLifecycle::Active,
        payload: json!({ "id": "flood-1" }),
        references: Vec::new(),
    }])
}

fn flood() -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new(WORLD, "incident", "flood-1"),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}

struct Host {
    canwu: Canwu,
    next_request: u64,
}

impl Host {
    fn new(plugins: &[&dyn SimulationPlugin]) -> Self {
        Self::with_scenario(plugins, scenario())
    }

    fn with_scenario(plugins: &[&dyn SimulationPlugin], scenario: Scenario) -> Self {
        Self {
            canwu: Canwu::new_with_plugins(133, scenario, plugins).unwrap(),
            next_request: 0,
        }
    }

    /// Admits one tracked command by person 1 and settles its boundary,
    /// which must not fail whatever the operation's outcome.
    fn accept(&mut self, key: &str, operation: MovementOperation) -> MovementOperationOutcomeV1 {
        let now = self.canwu.time();
        self.accept_at(key, operation, now)
    }

    /// As [`Self::accept`], for a command queued now for `now`, then runs
    /// to `now`. The command is admitted in the boundary at `now` and its
    /// operation settles in the next boundary at the same instant, so it
    /// acts after any due work admitted at `now`.
    fn accept_at(
        &mut self,
        key: &str,
        operation: MovementOperation,
        now: SimTime,
    ) -> MovementOperationOutcomeV1 {
        self.next_request += 1;
        let request = CommandRequest::new(
            CommandRequestId::new(self.next_request),
            self.canwu.revision(),
            CommandEnvelope::new(
                Issuer::Actor(PersonId::new(1)),
                movement_command(&MovementCommandV1 {
                    holder: holder(1),
                    operation_key: key.to_owned(),
                    operation,
                })
                .unwrap(),
            )
            .at_time(now),
        );
        self.canwu.enqueue_command(now, 0, request).unwrap();
        let wait = now.checked_sub(self.canwu.time()).unwrap();
        self.canwu.advance_canonical(wait).unwrap();
        let outcome = &self.canwu.command_attempts().last().unwrap().outcome;
        assert!(
            matches!(outcome, CommandAttemptOutcome::Accepted { .. }),
            "{key}: {outcome:?}"
        );
        self.state()
            .operation_outcome(&MovementOperationScopeV1::Holder(holder(1)), key)
            .unwrap()
            .unwrap()
            .clone()
    }

    fn run_until(&mut self, until: i64) {
        let duration = t(until).checked_sub(self.canwu.time()).unwrap();
        self.canwu.advance_canonical(duration).unwrap();
    }

    fn state(&self) -> MovementState {
        movement_state(&self.canwu).unwrap().unwrap().1
    }

    fn place(&self, execution: u64) -> RoutePlace {
        self.state()
            .present_place(TransportExecutionId(execution), self.canwu.time())
            .unwrap()
    }

    fn hold(&self, execution: u64) -> Option<MovementLegHoldV1> {
        self.state()
            .order_for_execution(TransportExecutionId(execution))
            .unwrap()
            .hold
            .clone()
    }

    fn arrival_due(&self, execution: u64) -> SimTime {
        let state = self.state();
        let due = state
            .order_for_execution(TransportExecutionId(execution))
            .unwrap()
            .pending_due
            .clone()
            .unwrap();
        assert_eq!(due.kind, MovementLegDueKind::Arrival);
        due.due_at
    }

    fn endpoint(&self, execution: u64) -> Option<RoutePlace> {
        self.state().executions[&TransportExecutionId(execution)]
            .current_endpoint
            .clone()
    }
}

fn applied(outcome: &MovementOperationOutcomeV1) {
    assert_eq!(
        outcome.disposition,
        MovementOperationDisposition::Applied,
        "{outcome:?}"
    );
}

fn rejected(outcome: &MovementOperationOutcomeV1) -> Option<MovementErrorCode> {
    assert_eq!(outcome.disposition, MovementOperationDisposition::Rejected);
    outcome.rejection_code
}

/// The movement reports a person holds about one execution, oldest first.
fn reports(run: &Canwu, person: u64, execution: u64) -> Vec<MovementReportV1> {
    run.viewer_for_actor(PersonId::new(person))
        .unwrap()
        .query_knowledge(&KnowledgeQuery {
            schemas: vec![movement_report_knowledge_schema_id()],
            view: KnowledgeHistoryView::FullHistory,
            limit: MAX_KNOWLEDGE_PAGE_SIZE,
            ..KnowledgeQuery::default()
        })
        .unwrap()
        .records
        .into_iter()
        .map(|record| serde_json::from_value::<MovementReportV1>(record.payload).unwrap())
        .filter(|report| report.execution == TransportExecutionId(execution))
        .collect()
}

/// Whether any object in `value` holds `key`.
fn has_key(value: &Value, key: &str) -> bool {
    match value {
        Value::Object(map) => map.contains_key(key) || map.values().any(|item| has_key(item, key)),
        Value::Array(items) => items.iter().any(|item| has_key(item, key)),
        _ => false,
    }
}

/// The acceptance case.
#[test]
fn gap_g133_movement_starts_and_is_reported_at_its_point() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    let start = point("b-a", 5_761);

    let route = plan("b", "a", Some(("b-a", 5_761)), DEPART);
    assert_eq!(
        route.legs[0]
            .planned_arrival_at
            .checked_sub(route.legs[0].planned_departure_at),
        Some(SimDuration::minutes(LEG)),
        "ceil(4,321 × 4,239 / 10,000)"
    );
    applied(&host.accept("retreat", order(1, route)));

    // Before departure the force waits at its point, not at either node.
    assert_eq!(host.endpoint(1), Some(start.clone()));
    assert_eq!(host.place(1), start);

    // It leaves at its planned departure and is due at `a` 1,832 minutes on.
    host.run_until(DEPART + 100);
    let state = host.state();
    let record = state.order_for_execution(TransportExecutionId(1)).unwrap();
    let due = record.pending_due.as_ref().unwrap();
    assert_eq!(
        (due.kind, due.due_at),
        (MovementLegDueKind::Arrival, t(DEPART + LEG))
    );
    assert_eq!(host.endpoint(1), Some(start.clone()));
    // 100 minutes in: 5,761 + floor(4,239 × 100 / 1,832) = 5,992.
    assert_eq!(host.place(1), point("b-a", 5_992));

    // A full save and a continuation checkpoint taken mid-leg restore and
    // continue exactly as the uninterrupted run.
    let mut restored =
        Canwu::from_snapshot_json_with_plugins(&host.canwu.snapshot_json().unwrap(), &plugins)
            .unwrap();
    let (checkpoint, hash) = host.canwu.continuation_checkpoint().unwrap();
    let mut continued = CompactedCanwu::from_continuation_checkpoint_json_verified(
        &checkpoint.to_json().unwrap(),
        &hash,
        &plugins,
    )
    .unwrap();
    assert_eq!(continued.checkpoint_hash(), host.canwu.checkpoint_hash());

    host.run_until(DEPART + LEG + 40);
    let remaining = t(DEPART + LEG + 40).checked_sub(restored.time()).unwrap();
    restored.advance_canonical(remaining).unwrap();
    continued.advance_canonical(remaining).unwrap();
    for (label, run) in [
        ("save", &restored as &dyn CanwuRun),
        ("continuation", &continued),
    ] {
        assert_eq!(
            movement_state(run).unwrap().unwrap().1,
            host.state(),
            "{label}"
        );
        assert_eq!(
            run.checkpoint_hash(),
            host.canwu.checkpoint_hash(),
            "{label}"
        );
    }

    // The leg took its prorated minutes and the force settled at `a`.
    let state = host.state();
    let execution = &state.executions[&TransportExecutionId(1)];
    assert_eq!(execution.state, TransportExecutionState::Settled);
    assert_eq!(
        (
            execution.legs[0].actual_departure_at,
            execution.legs[0].actual_arrival_at
        ),
        (Some(t(DEPART)), Some(t(DEPART + LEG)))
    );
    assert_eq!(host.endpoint(1), Some(node("a")));

    // Every report, the owner's and the delayed observer's, reads the point
    // as the origin and the leg's start, and the point until the arrival
    // at `a`; none ever names `b`.
    for person in [1, 3] {
        let published = reports(&host.canwu, person, 1);
        assert!(published.len() >= 2, "person {person}");
        for report in &published {
            assert_eq!(report.origin, start, "person {person}");
            assert_eq!(report.legs[0].from, start, "person {person}");
            let arrived = report.legs[0].arrived_at.is_some();
            assert_eq!(
                report.last_known_endpoint,
                if arrived { node("a") } else { start.clone() },
                "person {person} at {:?}",
                report.observed_as_of
            );
        }
        let last = published.last().unwrap();
        assert_eq!(last.phase, MovementPhaseV1::Settled, "person {person}");
        assert_eq!(last.last_known_endpoint, node("a"));
        // On the wire a point is an object and a node a bare id.
        let wire = serde_json::to_value(last).unwrap();
        assert_eq!(wire["origin"], json!({ "connection": "b-a", "bp": 5_761 }));
        assert_eq!(wire["legs"][0]["from"], wire["origin"]);
        assert_eq!(wire["last_known_endpoint"], json!("a"));
    }

    // Exact replay reproduces the run.
    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(movement_state(&replayed).unwrap().unwrap().1, host.state());
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());
}

/// A movement planned without a start, and one planned from 0 on its first
/// connection, keep the bytes and hashes of an ordinary movement: no start
/// point or place object anywhere in the run, and the same checkpoint hash.
#[test]
fn gap_g133_start_zero_keeps_bytes_and_hashes() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let plain = plan("a", "c", None, DEPART);
    let from_zero = plan("a", "c", Some(("a-c", 0)), DEPART);
    assert_eq!(from_zero, plain);
    // A plan written without the field, as an earlier host wrote it, reads
    // as the same plan.
    let wire = serde_json::to_value(&plain).unwrap();
    assert!(!has_key(&wire, "start_bp"));
    assert_eq!(serde_json::from_value::<RoutePlan>(wire).unwrap(), plain);

    let mut runs = Vec::new();
    for route in [plain, from_zero] {
        let mut host = Host::new(&plugins);
        applied(&host.accept("march", order(1, route)));
        host.run_until(DEPART + 50);
        host.run_until(DEPART + 200);
        runs.push(host);
    }
    assert_eq!(
        runs[0].canwu.checkpoint_hash(),
        runs[1].canwu.checkpoint_hash()
    );
    let host = &runs[0];
    assert_eq!(
        host.state().executions[&TransportExecutionId(1)].state,
        TransportExecutionState::Settled
    );
    let snapshot: Value = serde_json::from_str(&host.canwu.snapshot_json().unwrap()).unwrap();
    for key in ["start_bp", "bp"] {
        assert!(!has_key(&snapshot, key), "{key}");
    }
    let state = serde_json::to_value(host.state()).unwrap();
    assert_eq!(state["executions"]["1"]["current_endpoint"], json!("c"));
    for person in [1, 3] {
        for report in reports(&host.canwu, person, 1) {
            let wire = serde_json::to_value(&report).unwrap();
            assert_eq!(wire["origin"], json!("a"));
            assert_eq!(wire["legs"][0]["from"], json!("a"));
            assert!(wire["last_known_endpoint"].is_string());
            assert!(!has_key(&wire, "bp"));
        }
    }
}

/// A start at the far end, beyond it, or on a later leg is a recorded
/// refusal with its own code, at order admission and at a reroute; the
/// boundary stands and later valid work proceeds.
#[test]
fn gap_g133_refused_start_points_are_recorded() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    let valid = plan("b", "c", Some(("b-a", 5_761)), DEPART);
    let refused = |edit: &dyn Fn(&mut RoutePlan)| {
        let mut route = valid.clone();
        edit(&mut route);
        route
    };
    for (id, key, route, code) in [
        (
            1,
            "far-end",
            refused(&|route| route.legs[0].start_bp = 10_000),
            MovementErrorCode::StartPointEmptyLeg,
        ),
        (
            2,
            "beyond",
            refused(&|route| route.legs[0].start_bp = 10_001),
            MovementErrorCode::StartPointOutOfRange,
        ),
        (
            3,
            "later-leg",
            refused(&|route| route.legs[1].start_bp = 1),
            MovementErrorCode::StartPointNotFirstLeg,
        ),
    ] {
        assert_eq!(
            rejected(&host.accept(key, order(id, route))),
            Some(code),
            "{key}"
        );
        assert!(
            !host
                .state()
                .executions
                .contains_key(&TransportExecutionId(id)),
            "{key}"
        );
    }
    applied(&host.accept("valid", order(4, valid.clone())));

    // A reroute of the waiting movement is refused alike.
    let mut far_end = valid.clone();
    far_end.legs[0].start_bp = 10_000;
    assert_eq!(
        rejected(&host.accept("reroute-far-end", reroute(4, 2, far_end, host.canwu.time()))),
        Some(MovementErrorCode::StartPointEmptyLeg)
    );
    let mut later = valid;
    later.legs[1].start_bp = 9_999;
    assert_eq!(
        rejected(&host.accept("reroute-later-leg", reroute(4, 2, later, host.canwu.time()))),
        Some(MovementErrorCode::StartPointNotFirstLeg)
    );
    assert_eq!(
        host.state().executions[&TransportExecutionId(4)]
            .revisions
            .len(),
        1
    );
    host.run_until(DEPART + LEG + 200);
    assert_eq!(
        host.state().executions[&TransportExecutionId(4)].state,
        TransportExecutionState::Settled
    );
}

/// A reroute leaves from where the movement stands. Before departure that is
/// its start point, on the same connection; after a failure mid-leg it is
/// the point the leg reached, here in the reversed connection's frame.
#[test]
fn gap_g133_reroute_mid_leg_carries_the_present_point() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "c", Some(("b-a", 5_761)), DEPART)),
    ));
    let now = host.canwu.time();

    // Waiting at 5,761 on `b-a`, the force cannot leave from `b`, nor from
    // another point; it can leave later from the same point.
    assert_eq!(
        rejected(&host.accept("from-node", reroute(1, 2, plan("b", "c", None, 50), now))),
        Some(MovementErrorCode::StartPointMismatch)
    );
    assert_eq!(
        rejected(&host.accept(
            "other-point",
            reroute(1, 2, plan("b", "c", Some(("b-a", 5_760)), 50), now)
        )),
        Some(MovementErrorCode::StartPointMismatch)
    );
    applied(&host.accept(
        "later",
        reroute(1, 2, plan("b", "c", Some(("b-a", 5_761)), 50), now),
    ));
    assert_eq!(host.endpoint(1), Some(point("b-a", 5_761)));

    // It leaves at 50 and is ambushed about halfway.
    host.run_until(50 + 916);
    applied(&host.accept(
        "ambush",
        MovementOperation::FailLeg {
            execution: TransportExecutionId(1),
            leg: LegExecutionId(3),
            reason: "ambushed".to_owned(),
        },
    ));
    let state = host.state();
    let failed = &state.executions[&TransportExecutionId(1)].legs[2];
    // `FailLeg` carries the host's cause.
    assert_eq!(failed.failure_reason.as_deref(), Some("ambushed"));
    let (departed, failed_at) = (
        failed.actual_departure_at.unwrap(),
        failed.failed_at.unwrap(),
    );
    assert_eq!(departed, t(50));
    let elapsed = u32::try_from(failed_at.checked_sub(departed).unwrap().as_minutes()).unwrap();
    // Progress floors from the start point over the prorated 1,832 minutes.
    let reached = 5_761 + 4_239 * elapsed / 1_832;
    assert!(reached > 5_761 && reached < 10_000);
    assert_eq!(host.place(1), point("b-a", reached));
    // The reroute settles at the instant of the failure: the force never
    // spends an instant at either node.
    let now = host.canwu.time();
    assert_eq!(now, failed_at);

    // Falling back to `b` on `a-b` leaves from 10,000 minus the point.
    let back = 10_000 - reached;
    assert_eq!(
        rejected(&host.accept(
            "back-wrong",
            reroute(1, 3, plan("a", "c", Some(("a-b", back + 1)), 966), now)
        )),
        Some(MovementErrorCode::StartPointMismatch)
    );
    assert_eq!(
        rejected(&host.accept(
            "on-wrong",
            reroute(1, 3, plan("b", "c", Some(("b-a", reached + 1)), 966), now)
        )),
        Some(MovementErrorCode::StartPointMismatch)
    );
    let fall_back = plan("a", "c", Some(("a-b", back)), 966);
    assert_eq!(fall_back.legs[0].connection.as_str(), "a-b");
    let minutes = (i64::from(reached) * ROAD + 9_999) / 10_000;
    assert_eq!(
        fall_back.legs[0]
            .planned_arrival_at
            .checked_sub(fall_back.legs[0].planned_departure_at),
        Some(SimDuration::minutes(minutes))
    );
    applied(&host.accept("back", reroute(1, 3, fall_back, now)));
    let rerouted = point("a-b", back);
    assert_eq!(host.endpoint(1), Some(rerouted.clone()));
    assert_eq!(host.place(1), rerouted);

    host.run_until(966 + minutes + 400);
    let state = host.state();
    let execution = &state.executions[&TransportExecutionId(1)];
    assert_eq!(execution.state, TransportExecutionState::Settled);
    let back_leg = &execution.legs[4];
    assert_eq!(
        (back_leg.actual_departure_at, back_leg.actual_arrival_at),
        (Some(t(966)), Some(t(966 + minutes)))
    );
    assert_eq!(host.endpoint(1), Some(node("c")));

    // The owner was told of each place in turn and never placed at a node it
    // did not reach: the start point, the fall-back point, `b`, then `c`.
    let published = reports(&host.canwu, 1, 1);
    let mut places = published
        .iter()
        .map(|report| report.last_known_endpoint.clone())
        .collect::<Vec<_>>();
    places.dedup();
    assert_eq!(
        places,
        vec![point("b-a", 5_761), rerouted, node("b"), node("c")]
    );
    assert!(
        published
            .iter()
            .all(|report| report.origin == point("b-a", 5_761))
    );

    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(movement_state(&replayed).unwrap().unwrap().1, host.state());
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());
}

/// The ruling of 0.29.0: a hold of a leg under way freezes it at its
/// present point from the hold's start until `until`; the leg then walks the
/// planned minutes it had left. A later hold keeps the frozen point; a hold
/// set after an earlier one ended freezes where the walk resumed to. A
/// departure hold is unchanged and keeps its bytes.
#[test]
fn gap_g133_delay_leg_freezes_the_leg_at_its_point() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    let start = point("b-a", 5_761);
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "a", Some(("b-a", 5_761)), DEPART)),
    ));

    // A departure hold: the force waits at its point, and the hold keeps
    // the bytes of a hold before 0.29.0.
    applied(&host.accept("wait", delay(1, 1, 40)));
    let wire = serde_json::to_value(host.hold(1).unwrap()).unwrap();
    let mut keys = wire
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(
        keys,
        [
            "held_at",
            "kind",
            "leg",
            "reason",
            "retime_later_legs",
            "scheduled_at",
            "until"
        ]
    );
    host.run_until(30);
    assert_eq!(host.endpoint(1), Some(start.clone()));
    assert_eq!(host.place(1), start);

    // It leaves at 40, due at 40 + 1,832 = 1,872. A hundred minutes on it
    // stands at 5,761 + floor(4,239 × 100 / 1,832) = 5,992, where a hold
    // until 500 freezes it, with 1,732 minutes still to walk.
    host.run_until(140);
    assert_eq!(host.arrival_due(1), t(40 + LEG));
    assert_eq!(host.place(1), point("b-a", 5_992));
    applied(&host.accept("held", delay(1, 1, 500)));
    let hold = host.hold(1).unwrap();
    assert_eq!(
        (
            hold.kind,
            hold.scheduled_at,
            hold.until,
            hold.held_at,
            hold.frozen_bp,
            hold.remaining
        ),
        (
            MovementLegDueKind::Arrival,
            t(40 + LEG),
            t(500),
            t(140),
            Some(5_992),
            Some(SimDuration::minutes(1_732))
        )
    );
    assert_eq!(host.arrival_due(1), t(500 + 1_732));

    // The point holds through the hold; a save and a continuation taken
    // while frozen continue exactly.
    host.run_until(300);
    assert_eq!(host.place(1), point("b-a", 5_992));
    let mut restored =
        Canwu::from_snapshot_json_with_plugins(&host.canwu.snapshot_json().unwrap(), &plugins)
            .unwrap();
    let (checkpoint, hash) = host.canwu.continuation_checkpoint().unwrap();
    let mut continued = CompactedCanwu::from_continuation_checkpoint_json_verified(
        &checkpoint.to_json().unwrap(),
        &hash,
        &plugins,
    )
    .unwrap();

    // A later hold while frozen keeps the frozen point and minutes.
    applied(&host.accept("longer", delay(1, 1, 700)));
    let hold = host.hold(1).unwrap();
    assert_eq!(
        (hold.held_at, hold.frozen_bp, hold.remaining),
        (t(300), Some(5_992), Some(SimDuration::minutes(1_732)))
    );
    assert_eq!(host.arrival_due(1), t(700 + 1_732));
    host.run_until(699);
    assert_eq!(host.place(1), point("b-a", 5_992));

    // From 700 it walks on: at 800 it has walked 200 minutes, so it stands
    // at 5,761 + floor(4,239 × 200 / 1,832) = 6,223. A hold set then
    // freezes it there with 1,632 minutes left.
    host.run_until(800);
    assert_eq!(host.place(1), point("b-a", 6_223));
    applied(&host.accept("again", delay(1, 1, 900)));
    let hold = host.hold(1).unwrap();
    assert_eq!(
        (hold.frozen_bp, hold.remaining),
        (Some(6_223), Some(SimDuration::minutes(1_632)))
    );
    let arrival = 900 + 1_632;
    assert_eq!(host.arrival_due(1), t(arrival));
    // Its reports still read its starting point until it arrives.
    let last = reports(&host.canwu, 1, 1).last().cloned().unwrap();
    assert_eq!(last.last_known_endpoint, start);
    assert_eq!(last.detail.unwrap().hold.unwrap().frozen_bp, Some(6_223));

    host.run_until(arrival + 10);
    let state = host.state();
    let execution = &state.executions[&TransportExecutionId(1)];
    assert_eq!(execution.state, TransportExecutionState::Settled);
    assert_eq!(execution.legs[0].actual_arrival_at, Some(t(arrival)));
    assert_eq!(host.endpoint(1), Some(node("a")));

    // The save and the continuation, given the same later operations,
    // agree with the uninterrupted run, and exact replay reproduces it.
    for (key, until) in [("longer", 700), ("again", 900)] {
        let at = if key == "longer" { 300 } else { 800 };
        for run in [&mut restored as &mut dyn CanwuRunMut, &mut continued] {
            run.settle_delay(key, until, at);
        }
    }
    for run in [&mut restored as &mut dyn CanwuRunMut, &mut continued] {
        run.run_to(arrival + 10);
    }
    assert_eq!(movement_state(&restored).unwrap().unwrap().1, host.state());
    assert_eq!(restored.checkpoint_hash(), host.canwu.checkpoint_hash());
    assert_eq!(movement_state(&continued).unwrap().unwrap().1, host.state());
    assert_eq!(continued.checkpoint_hash(), host.canwu.checkpoint_hash());
    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());
}

/// The same `accept` on a restored or continued run, with the request ids
/// the uninterrupted run used.
trait CanwuRunMut {
    fn settle_delay(&mut self, key: &str, until: i64, at: i64);
    fn settle(&mut self, id: u64, key: &str, operation: MovementOperation, at: i64);
    fn run_to(&mut self, until: i64);
}

/// Request ids of the delay test's later holds in the uninterrupted run:
/// the order, the departure hold, and the first hold under way came first.
fn delay_request_id(key: &str) -> u64 {
    match key {
        "longer" => 4,
        _ => 5,
    }
}

fn delay_request(key: &str, until: i64, at: i64, revision: u64) -> CommandRequest {
    operation_request(delay_request_id(key), key, delay(1, 1, until), at, revision)
}

/// Person 1's tracked command `id` for `operation` at `at`.
fn operation_request(
    id: u64,
    key: &str,
    operation: MovementOperation,
    at: i64,
    revision: u64,
) -> CommandRequest {
    CommandRequest::new(
        CommandRequestId::new(id),
        revision,
        CommandEnvelope::new(
            Issuer::Actor(PersonId::new(1)),
            movement_command(&MovementCommandV1 {
                holder: holder(1),
                operation_key: key.to_owned(),
                operation,
            })
            .unwrap(),
        )
        .at_time(t(at)),
    )
}

impl CanwuRunMut for Canwu {
    fn settle_delay(&mut self, key: &str, until: i64, at: i64) {
        self.advance_canonical(t(at).checked_sub(self.time()).unwrap())
            .unwrap();
        let request = delay_request(key, until, at, self.revision());
        self.enqueue_command(t(at), 0, request).unwrap();
        self.advance_canonical(SimDuration::ZERO).unwrap();
    }

    fn settle(&mut self, id: u64, key: &str, operation: MovementOperation, at: i64) {
        self.advance_canonical(t(at).checked_sub(self.time()).unwrap())
            .unwrap();
        let request = operation_request(id, key, operation, at, self.revision());
        self.enqueue_command(t(at), 0, request).unwrap();
        self.advance_canonical(SimDuration::ZERO).unwrap();
    }

    fn run_to(&mut self, until: i64) {
        self.advance_canonical(t(until).checked_sub(self.time()).unwrap())
            .unwrap();
    }
}

impl CanwuRunMut for CompactedCanwu {
    fn settle_delay(&mut self, key: &str, until: i64, at: i64) {
        self.advance_canonical(t(at).checked_sub(self.time()).unwrap())
            .unwrap();
        let request = delay_request(key, until, at, self.revision());
        self.enqueue_command(t(at), 0, request).unwrap();
        self.advance_canonical(SimDuration::ZERO).unwrap();
    }

    fn settle(&mut self, id: u64, key: &str, operation: MovementOperation, at: i64) {
        self.advance_canonical(t(at).checked_sub(self.time()).unwrap())
            .unwrap();
        let request = operation_request(id, key, operation, at, self.revision());
        self.enqueue_command(t(at), 0, request).unwrap();
        self.advance_canonical(SimDuration::ZERO).unwrap();
    }

    fn run_to(&mut self, until: i64) {
        self.advance_canonical(t(until).checked_sub(self.time()).unwrap())
            .unwrap();
    }
}

/// A hold set the instant the leg reaches its node holds it at the node,
/// never at 9,999, and it arrives when the hold ends. Only input admitted in
/// the arrival's own boundary acts before the arrival: an incident queued
/// for that instant does; a command sent for it acts in the next boundary,
/// after the leg has arrived, and is rejected.
#[test]
fn gap_g133_hold_at_the_node_holds_the_leg_there() {
    let movement = incident_movement();
    let plugins: [&dyn SimulationPlugin; 2] = [&movement, &WorldPlugin];
    let reached = DEPART + LEG;

    // The incident, queued from the minute before for the arrival's
    // instant, is admitted with the arrival due and settles first.
    let mut host = Host::with_scenario(&plugins, incident_scenario());
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "a", Some(("b-a", 5_761)), DEPART)),
    ));
    host.run_until(reached - 1);
    host.canwu
        .enqueue_plugin_ingress(
            movement_incident_ingress(
                &MovementIncidentV1 {
                    operation_key: "at-the-node".to_owned(),
                    evidence: flood(),
                    operation: delay(1, 1, reached + 60),
                },
                t(reached),
            )
            .unwrap(),
        )
        .unwrap();
    host.run_until(reached);
    applied(
        host.state()
            .operation_outcome(
                &MovementOperationScopeV1::EvidenceKind(DomainRecordKind::for_type::<Incident>()),
                "at-the-node",
            )
            .unwrap()
            .unwrap(),
    );
    let hold = host.hold(1).unwrap();
    assert_eq!(
        (hold.frozen_bp, hold.remaining),
        (Some(10_000), Some(SimDuration::ZERO))
    );
    assert_eq!(host.arrival_due(1), t(reached + 60));
    assert_eq!(host.place(1), node("a"));
    host.run_until(reached + 30);
    assert_eq!(host.place(1), node("a"));
    // The execution has not arrived: its endpoint is still the start point.
    assert_eq!(host.endpoint(1), Some(point("b-a", 5_761)));
    host.run_until(reached + 61);
    let state = host.state();
    assert_eq!(
        state.executions[&TransportExecutionId(1)].legs[0].actual_arrival_at,
        Some(t(reached + 60))
    );
    assert_eq!(host.endpoint(1), Some(node("a")));
    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());

    // The same hold sent as a command for the arrival's instant settles in
    // the boundary after the arrival: it is rejected and the leg arrived on
    // time.
    let mut host = Host::with_scenario(&plugins, incident_scenario());
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "a", Some(("b-a", 5_761)), DEPART)),
    ));
    host.run_until(reached - 1);
    rejected(&host.accept_at("at-the-node", delay(1, 1, reached + 60), t(reached)));
    host.run_until(reached + 10);
    let state = host.state();
    let execution = &state.executions[&TransportExecutionId(1)];
    assert_eq!(execution.legs[0].actual_arrival_at, Some(t(reached)));
    assert_eq!(execution.state, TransportExecutionState::Settled);
    assert_eq!(host.endpoint(1), Some(node("a")));
}

/// A leg that fails while frozen keeps the point it stopped at, however
/// long the force then waits, through a save and a continuation, and a
/// node-start reroute after a failure mid-connection moves the endpoint and
/// the reports to that node, so a second reroute from it is accepted. A
/// tampered stopped point is refused on restore.
#[test]
fn gap_g133_node_reroute_after_a_failure_mid_connection_stands_at_the_node() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "c", Some(("b-a", 5_761)), DEPART)),
    ));
    // Frozen at 5,992 from 110 until 2,000, it fails at 900.
    host.run_until(DEPART + 100);
    applied(&host.accept("held", delay(1, 1, 2_000)));
    host.run_until(900);
    applied(&host.accept(
        "ambush",
        MovementOperation::FailLeg {
            execution: TransportExecutionId(1),
            leg: LegExecutionId(1),
            reason: "ambushed".to_owned(),
        },
    ));
    assert_eq!(
        host.state()
            .order_for_execution(TransportExecutionId(1))
            .unwrap()
            .stopped_bp,
        Some(5_992)
    );
    host.run_until(1_000);
    assert_eq!(host.place(1), point("b-a", 5_992));

    // The stopped point is in the save and the continuation.
    let saved = host.canwu.snapshot_json().unwrap();
    assert!(has_key(
        &serde_json::from_str(&saved).unwrap(),
        "stopped_bp"
    ));
    let mut restored = Canwu::from_snapshot_json_with_plugins(&saved, &plugins).unwrap();
    let (checkpoint, hash) = host.canwu.continuation_checkpoint().unwrap();
    let checkpoint = checkpoint.to_json().unwrap();
    assert!(has_key(
        &serde_json::from_str(&checkpoint).unwrap(),
        "stopped_bp"
    ));
    let mut continued =
        CompactedCanwu::from_continuation_checkpoint_json_verified(&checkpoint, &hash, &plugins)
            .unwrap();
    for run in [&restored as &dyn CanwuRun, &continued] {
        assert_eq!(
            movement_state(run)
                .unwrap()
                .unwrap()
                .1
                .order_for_execution(TransportExecutionId(1))
                .unwrap()
                .stopped_bp,
            Some(5_992)
        );
    }

    // A stopped point below the leg's start, or ahead of where the leg
    // would have stood unheld at the failure (5,761 + floor(4,239 × 890 /
    // 1,832) = 7,820), is refused.
    let (record, state) = movement_state(&host.canwu).unwrap().unwrap();
    for stopped in [5_760, 7_821] {
        assert_refused(
            &plugins,
            &record,
            &state,
            &|state| {
                state
                    .orders
                    .get_mut(&MovementOrderId(1))
                    .unwrap()
                    .stopped_bp = Some(stopped);
            },
            "a stopped point lies on its leg",
        );
    }

    // A replacement from the node `a` is accepted after the failure, and
    // the force then stands at `a`: endpoint, present place, and report.
    let now = host.canwu.time();
    applied(&host.accept("from-a", reroute(1, 2, plan("a", "c", None, 1_500), now)));
    assert_eq!(host.endpoint(1), Some(node("a")));
    assert_eq!(host.place(1), node("a"));
    let last = reports(&host.canwu, 1, 1).last().cloned().unwrap();
    assert_eq!(last.last_known_endpoint, node("a"));
    assert_eq!(last.origin, point("b-a", 5_761));
    // A second reroute from `a`, before the first departs, is accepted.
    applied(&host.accept(
        "from-a-later",
        reroute(1, 3, plan("a", "c", None, 1_600), now),
    ));
    assert_eq!(host.endpoint(1), Some(node("a")));
    host.run_until(1_800);
    assert_eq!(
        host.state().executions[&TransportExecutionId(1)].state,
        TransportExecutionState::Settled
    );
    assert_eq!(host.endpoint(1), Some(node("c")));

    // The save and the continuation, given the same reroutes (requests 4
    // and 5, after the order, the hold, and the failure), agree with the
    // uninterrupted run.
    for run in [&mut restored as &mut dyn CanwuRunMut, &mut continued] {
        run.settle(
            4,
            "from-a",
            reroute(1, 2, plan("a", "c", None, 1_500), now),
            1_000,
        );
        run.settle(
            5,
            "from-a-later",
            reroute(1, 3, plan("a", "c", None, 1_600), now),
            1_000,
        );
        run.run_to(1_800);
    }
    assert_eq!(movement_state(&restored).unwrap().unwrap().1, host.state());
    assert_eq!(restored.checkpoint_hash(), host.canwu.checkpoint_hash());
    assert_eq!(movement_state(&continued).unwrap().unwrap().1, host.state());
    assert_eq!(continued.checkpoint_hash(), host.canwu.checkpoint_hash());

    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());
}

/// A movement that started mid-connection, reached `a`, and failed on its
/// next leg stands at `b` once a reroute leaves from `b`: the endpoint, the
/// present place, and the report agree, a second reroute from `b` is
/// accepted, and one from `a` is refused.
#[test]
fn gap_g133_node_reroute_after_an_arrival_stands_at_the_new_node() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "c", Some(("b-a", 5_761)), DEPART)),
    ));
    let reached = DEPART + LEG;
    host.run_until(reached + 18);
    assert_eq!(host.endpoint(1), Some(node("a")));

    // Standing on a connection is refused once the first leg has arrived.
    let (record, state) = movement_state(&host.canwu).unwrap().unwrap();
    assert_refused(
        &plugins,
        &record,
        &state,
        &|state| {
            state
                .executions
                .get_mut(&TransportExecutionId(1))
                .unwrap()
                .current_endpoint = Some(point("b-a", 5_761));
        },
        "stands on a connection only at its active itinerary's start point",
    );

    // `a-c` is under way; it fails, and the force falls back from `b`.
    applied(&host.accept(
        "ambush",
        MovementOperation::FailLeg {
            execution: TransportExecutionId(1),
            leg: LegExecutionId(2),
            reason: "ambushed".to_owned(),
        },
    ));
    let now = host.canwu.time();
    applied(&host.accept("from-b", reroute(1, 2, plan("b", "c", None, 1_900), now)));
    assert_eq!(host.endpoint(1), Some(node("b")));
    assert_eq!(host.place(1), node("b"));
    let last = reports(&host.canwu, 1, 1).last().cloned().unwrap();
    assert_eq!(last.last_known_endpoint, node("b"));
    host.state().validate().unwrap();

    // The place every reader shows can be left from; the node it reached
    // before cannot.
    assert_eq!(
        rejected(&host.accept("from-a", reroute(1, 3, plan("a", "c", None, 1_950), now))),
        Some(MovementErrorCode::InvalidOperation)
    );
    applied(&host.accept(
        "from-b-later",
        reroute(1, 3, plan("b", "c", None, 1_950), now),
    ));
    assert_eq!(host.endpoint(1), Some(node("b")));
    host.state().validate().unwrap();

    host.run_until(2_200);
    assert_eq!(
        host.state().executions[&TransportExecutionId(1)].state,
        TransportExecutionState::Settled
    );
    assert_eq!(host.endpoint(1), Some(node("c")));
    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());
}

/// Refuses `state`, after `edit`, as a corrupt record twice: through the
/// validator in memory, and when seeded as the movement runtime record of a
/// new run, whose plugin activation runs the check restore runs. Both name
/// `message`.
fn assert_refused(
    plugins: &[&dyn SimulationPlugin],
    record: &DomainRecord,
    state: &MovementState,
    edit: &dyn Fn(&mut MovementState),
    message: &str,
) {
    let mut tampered = state.clone();
    edit(&mut tampered);
    let error = tampered.validate().unwrap_err();
    assert_eq!(error.code, MovementErrorCode::InvalidState, "{error:?}");
    assert!(error.message.contains(message), "{error:?}");
    assert_eq!(
        CanwuError::from(error.clone()).code,
        ErrorCode::InvalidDomainRecord
    );
    let Err(error) = Canwu::new_with_plugins(133, seeded(record, &tampered), plugins) else {
        panic!("a run seeded with the tampered state was built");
    };
    assert_eq!(error.code, ErrorCode::InvalidDomainRecord, "{error:?}");
    assert!(error.message.contains(message), "{error:?}");
}

/// A scenario whose initial movement runtime record holds `state`.
fn seeded(record: &DomainRecord, state: &MovementState) -> Scenario {
    let mut record = record.clone();
    record.version = 1;
    record.payload = serde_json::to_value(state).unwrap();
    scenario().with_domain_records(vec![record])
}

/// Rewrites every object in `value` for which `edit` returns true; returns
/// how many it rewrote.
fn tamper(value: &mut Value, edit: &dyn Fn(&mut Map<String, Value>) -> bool) -> usize {
    match value {
        Value::Object(map) => {
            let own = usize::from(edit(map));
            own + map
                .values_mut()
                .map(|item| tamper(item, edit))
                .sum::<usize>()
        }
        Value::Array(items) => items.iter_mut().map(|item| tamper(item, edit)).sum(),
        _ => 0,
    }
}

/// The runtime validator, which restore runs on the persisted movement
/// state, refuses a start point admission would refuse, an endpoint that is
/// not the active itinerary's start point, a frozen point that is not where
/// the hold's walked minutes reach, a frozen point on a departure hold, and
/// a stopped point on a leg that did not fail under way, as a corrupt domain
/// record: in memory, and when the state is seeded into a new run. A
/// tampered save is refused by the snapshot's integrity check.
#[test]
fn gap_g133_tampered_points_are_refused_on_restore() {
    let movement = MovementPlugin::default();
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(&plugins);
    applied(&host.accept(
        "retreat",
        order(1, plan("b", "c", Some(("b-a", 5_761)), DEPART)),
    ));
    host.run_until(DEPART + 100);
    applied(&host.accept("held", delay(1, 1, 500)));
    let (record, state) = movement_state(&host.canwu).unwrap().unwrap();
    state.validate().unwrap();
    // The untampered state seeds a new run.
    Canwu::new_with_plugins(133, seeded(&record, &state), &plugins).unwrap();
    let refused = |edit: &dyn Fn(&mut MovementState), message: &str| {
        assert_refused(&plugins, &record, &state, edit, message);
    };
    let execution = TransportExecutionId(1);
    let refused_start = "persisted itinerary revision has a refused start point";
    let off_start = "stands on a connection only at its active itinerary's start point";
    let off_walk = "freezes its leg at the point its walked minutes reach";
    refused(
        &|state| {
            state.executions.get_mut(&execution).unwrap().revisions[0]
                .plan
                .legs[0]
                .start_bp = 10_000;
        },
        refused_start,
    );
    refused(
        &|state| {
            state.executions.get_mut(&execution).unwrap().revisions[0]
                .plan
                .legs[1]
                .start_bp = 1;
        },
        refused_start,
    );
    refused(
        &|state| {
            state
                .executions
                .get_mut(&execution)
                .unwrap()
                .current_endpoint = Some(point("a-c", 5_000));
        },
        off_start,
    );
    refused(
        &|state| {
            state
                .executions
                .get_mut(&execution)
                .unwrap()
                .current_endpoint = Some(point("b-a", 5_760));
        },
        off_start,
    );
    refused(
        &|state| {
            state
                .executions
                .get_mut(&execution)
                .unwrap()
                .current_endpoint = Some(point("b-a", 0));
        },
        "strictly between its nodes",
    );
    // On the start point, but past the first leg.
    refused(
        &|state| {
            state
                .executions
                .get_mut(&execution)
                .unwrap()
                .current_leg_index = 1;
        },
        off_start,
    );
    refused(
        &|state| {
            let record = state.orders.get_mut(&MovementOrderId(1)).unwrap();
            record.hold.as_mut().unwrap().frozen_bp = Some(5_993);
        },
        off_walk,
    );
    // Without the point, the held due still matches: only the freeze check
    // refuses it.
    refused(
        &|state| {
            let record = state.orders.get_mut(&MovementOrderId(1)).unwrap();
            record.hold.as_mut().unwrap().frozen_bp = None;
        },
        off_walk,
    );
    refused(
        &|state| {
            state
                .orders
                .get_mut(&MovementOrderId(1))
                .unwrap()
                .stopped_bp = Some(5_992);
        },
        "a stopped point needs a leg that failed under way",
    );

    // A departure hold freezes no point.
    let mut waiting = Host::new(&plugins);
    applied(&waiting.accept(
        "retreat",
        order(1, plan("b", "c", Some(("b-a", 5_761)), DEPART)),
    ));
    applied(&waiting.accept("wait", delay(1, 1, 40)));
    let (waiting_record, waiting_state) = movement_state(&waiting.canwu).unwrap().unwrap();
    assert_refused(
        &plugins,
        &waiting_record,
        &waiting_state,
        &|state| {
            let record = state.orders.get_mut(&MovementOrderId(1)).unwrap();
            record.hold.as_mut().unwrap().frozen_bp = Some(5_761);
        },
        "a departure hold freezes no point",
    );

    // The same tampering in a save is refused on restore, by the snapshot's
    // integrity check before any plugin check.
    let saved: Value = serde_json::from_str(&host.canwu.snapshot_json().unwrap()).unwrap();
    for edit in [forge_endpoint, forge_frozen_point, forge_start_point] {
        let mut forged = saved.clone();
        assert!(tamper(&mut forged, &edit) > 0);
        assert!(
            Canwu::from_snapshot_json_with_plugins(
                &serde_json::to_string(&forged).unwrap(),
                &plugins
            )
            .is_err()
        );
    }
}

fn forge_endpoint(map: &mut Map<String, Value>) -> bool {
    if map.get("current_endpoint") == Some(&json!({ "connection": "b-a", "bp": 5_761 })) {
        map.insert(
            "current_endpoint".to_owned(),
            json!({ "connection": "a-c", "bp": 5_000 }),
        );
        return true;
    }
    false
}

fn forge_frozen_point(map: &mut Map<String, Value>) -> bool {
    if map.get("frozen_bp") == Some(&json!(5_992)) {
        map.insert("frozen_bp".to_owned(), json!(5_993));
        return true;
    }
    false
}

fn forge_start_point(map: &mut Map<String, Value>) -> bool {
    if map.get("start_bp") == Some(&json!(5_761)) {
        map.insert("start_bp".to_owned(), json!(10_000));
        return true;
    }
    false
}
