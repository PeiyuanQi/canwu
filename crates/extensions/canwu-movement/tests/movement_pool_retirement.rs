//! Public-API fixture for downstream gap G-149 (engine finding E-42) of the
//! `canwu-movement` lifecycle plugin.
//!
//! A capacity pool retires at the first lifecycle settlement more than
//! `outcome_retention_minutes` after its window ended, once no kept booking
//! names it. So `pools_per_runtime` bounds the pools a run keeps at once, not
//! over its life. A retired identity is never used again.

#![allow(clippy::too_many_lines)]

use canwu_api::{
    Canwu, CanwuError, CapacityBooking, CapacityBookingId, CommandAttemptOutcome, CommandEnvelope,
    CommandRequest, CommandRequestId, CompactedCanwu, EntityRef, Issuer, KnowledgeHolderRef,
    LegExecutionId, MovementInitiative, MovementOrder, MovementOrderId, MovementSubject,
    MovementSubjectRole, PersonId, ROUTING_ALGORITHM_VERSION, RouteCost, RouteLeg, RoutePlan,
    RoutingConnectionRef, RoutingNodeRef, Scenario, SimDuration, SimTime, SimulationPlugin,
    TransferMode, TransportCapacityPoolV1, TransportExecutionId,
};
use canwu_movement::{
    MovementBookingRequestV1, MovementCommandV1, MovementErrorCode, MovementLimitsV1,
    MovementOperation, MovementOperationDisposition, MovementOperationScopeV1,
    MovementOrderRequestV1, MovementPlugin, MovementPoolOfferV1, MovementRemoteObserverV1,
    MovementState, movement_command, movement_state,
};
use std::collections::{BTreeMap, BTreeSet};

const IDLE: &str = "pool.boats";
const NAMED: &str = "pool.ship";
const OWNER: u64 = 5;
const OBSERVER: u64 = 6;
const CUSTODIAN: u64 = 7;
/// The one leg leaves at 10 and arrives twenty days later.
const ARRIVAL: i64 = 10 + 20 * 24 * 60;
/// How long a pool stays after its window ended.
const RETENTION: i64 = MovementLimitsV1::CURRENT.outcome_retention_minutes;

fn t(minutes: i64) -> SimTime {
    SimTime::from_minutes(minutes)
}

fn holder(person: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(person))
}

/// A one-leg voyage a > b, watched from afar an hour behind, so that a report
/// wake settles a boundary an hour after the arrival.
fn voyage() -> MovementOperation {
    let plan = RoutePlan {
        algorithm_version: ROUTING_ALGORITHM_VERSION.to_owned(),
        policy_version: "fixture.policy.v1".to_owned(),
        planning_snapshot_digest: "fixture-snapshot".to_owned(),
        edge_conditions_digest: None,
        origin: RoutingNodeRef::new("a"),
        destination: RoutingNodeRef::new("b"),
        departure_at: t(10),
        estimated_arrival_at: t(ARRIVAL),
        cost: RouteCost {
            estimated_arrival_at: t(ARRIVAL),
            risk_per_mille: 0,
            resource_cost: 0,
            transfers: 0,
        },
        legs: vec![RouteLeg {
            connection: RoutingConnectionRef::new("a-b"),
            from: RoutingNodeRef::new("a"),
            to: RoutingNodeRef::new("b"),
            mode: TransferMode::Foot,
            planned_departure_at: t(10),
            planned_arrival_at: t(ARRIVAL),
            start_bp: 0,
        }],
        digest: "a>b".to_owned(),
    };
    MovementOperation::Order(MovementOrderRequestV1 {
        execution: TransportExecutionId(1),
        order: MovementOrder {
            id: MovementOrderId(1),
            subjects: vec![MovementSubject {
                entity: EntityRef::Person(PersonId::new(OWNER)),
                role: MovementSubjectRole::MovablePrincipal,
                quantity: None,
                expected_custody: None,
            }],
            origin: plan.origin.clone(),
            destination: plan.destination.clone(),
            plan,
            initiative: MovementInitiative::SelfDirected,
            ordered_at: t(0),
            expected_position_revision: 1,
        },
        delivery_attempt: None,
        operator: None,
        remote_observers: vec![MovementRemoteObserverV1 {
            holder: holder(OBSERVER),
            delay: SimDuration::minutes(60),
        }],
        authority_basis: None,
    })
}

/// Three places on `pool` for the voyage's leg.
fn places(id: u64, pool: &str) -> MovementOperation {
    MovementOperation::RequestBooking(MovementBookingRequestV1 {
        booking: CapacityBooking::new(
            CapacityBookingId(id),
            TransportExecutionId(1),
            "boat".to_owned(),
            t(10),
            t(20),
            3,
            0,
        )
        .unwrap(),
        pool: pool.to_owned(),
        leg: LegExecutionId(1),
        tie_break: format!("places-{id}"),
        replaces: None,
    })
}

fn offer(pool: &str, from: i64, until: i64, quantity: u64) -> MovementOperation {
    MovementOperation::OfferPool(MovementPoolOfferV1 {
        pool: pool.to_owned(),
        resource: "boat".to_owned(),
        window_from: t(from),
        window_until: t(until),
        quantity,
    })
}

struct Host {
    canwu: Canwu,
    next_request: u64,
}

impl Host {
    fn new(seed: u64, plugins: &[&dyn SimulationPlugin]) -> Self {
        let people = [OWNER, OBSERVER, CUSTODIAN]
            .into_iter()
            .map(|person| EntityRef::Person(PersonId::new(person)))
            .collect();
        Self {
            canwu: Canwu::new_with_plugins(seed, Scenario::new(t(0), people), plugins).unwrap(),
            next_request: 0,
        }
    }

    /// This run, saved and loaded.
    fn reload(&self, plugins: &[&dyn SimulationPlugin]) -> Self {
        let saved = self.canwu.snapshot_json().unwrap();
        Self {
            canwu: Canwu::from_snapshot_json_with_plugins(&saved, plugins).unwrap(),
            next_request: self.next_request,
        }
    }

    /// Admits several commands in one boundary, so their operations settle
    /// together; each must be admitted.
    fn accept(&mut self, commands: Vec<(u64, String, MovementOperation)>) {
        let now = self.canwu.time();
        let revision = self.canwu.revision();
        let first = self.canwu.command_attempts().len();
        let count = commands.len();
        for (offset, (person, key, operation)) in (0_u64..).zip(commands) {
            self.next_request += 1;
            let request = CommandRequest::new(
                CommandRequestId::new(self.next_request),
                revision + offset,
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(person)),
                    movement_command(&MovementCommandV1 {
                        holder: holder(person),
                        operation_key: key,
                        operation,
                    })
                    .unwrap(),
                )
                .at_time(now),
            );
            self.canwu.enqueue_command(now, 0, request).unwrap();
        }
        self.canwu.advance_canonical(SimDuration::ZERO).unwrap();
        let attempts = &self.canwu.command_attempts()[first..];
        assert_eq!(attempts.len(), count);
        assert!(
            attempts
                .iter()
                .all(|attempt| matches!(attempt.outcome, CommandAttemptOutcome::Accepted { .. }))
        );
    }

    fn run_until(&mut self, until: i64) {
        let duration = t(until).checked_sub(self.canwu.time()).unwrap();
        self.canwu.advance_canonical(duration).unwrap();
    }

    fn state(&self) -> MovementState {
        movement_state(&self.canwu).unwrap().unwrap().1
    }

    /// The rejection code of one operation, `None` when it was applied.
    fn rejection(&self, person: u64, key: &str) -> Option<MovementErrorCode> {
        let state = self.state();
        let outcome = state
            .operation_outcome(&MovementOperationScopeV1::Holder(holder(person)), key)
            .unwrap()
            .unwrap();
        assert_eq!(
            outcome.disposition == MovementOperationDisposition::Applied,
            outcome.rejection_code.is_none()
        );
        outcome.rejection_code
    }
}

fn keyed(person: u64, key: &str, operation: MovementOperation) -> (u64, String, MovementOperation) {
    (person, key.to_owned(), operation)
}

fn retired(pools: &[&str]) -> BTreeSet<String> {
    pools.iter().map(|pool| (*pool).to_owned()).collect()
}

/// A run whose movement root is `state`, valid or not.
fn seeded(state: &MovementState, plugins: &[&dyn SimulationPlugin]) -> Result<Canwu, CanwuError> {
    let mut record = MovementState::default().into_initial_record().unwrap();
    record.payload = serde_json::to_value(state).unwrap();
    let people = vec![EntityRef::Person(PersonId::new(CUSTODIAN))];
    let scenario = Scenario::new(t(0), people).with_domain_records(vec![record]);
    Canwu::new_with_plugins(44, scenario, plugins)
}

#[test]
fn a_pool_retires_after_its_window_unless_a_kept_booking_names_it() {
    let movement = MovementPlugin::new([]);
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(42, &plugins);
    host.accept(vec![
        keyed(CUSTODIAN, "idle", offer(IDLE, 0, 100, 5)),
        keyed(CUSTODIAN, "named", offer(NAMED, 0, 20, 5)),
        keyed(OWNER, "order", voyage()),
    ]);
    host.accept(vec![
        keyed(CUSTODIAN, "idle-longer", offer(IDLE, 0, 200, 5)),
        keyed(OWNER, "places", places(1, NAMED)),
    ]);

    // The last minute of the retention: both windows have ended, and both
    // pools are still there. A save taken here holds an ended pool that has
    // not retired yet.
    host.run_until(200 + RETENTION);
    host.accept(vec![keyed(
        CUSTODIAN,
        "tick",
        offer("pool.a", 0, 90_000, 1),
    )]);
    assert_eq!(host.state().pools[IDLE].revision, 2);
    assert_eq!(host.state().pools[NAMED].consumed, 3);
    let mut early = host.reload(&plugins);

    for run in [&mut host, &mut early] {
        // A minute later the idle pool has retired. The other one's window
        // ended first, but the leg under way still holds its booking.
        run.run_until(201 + RETENTION);
        run.accept(vec![
            keyed(OWNER, "late", places(2, IDLE)),
            keyed(CUSTODIAN, "extend", offer(IDLE, 0, 90_000, 5)),
            keyed(OWNER, "take", offer(IDLE, 0, 90_000, 5)),
            keyed(OWNER, "named-still", offer(NAMED, 0, 20, 9)),
        ]);
        let state = run.state();
        assert!(!state.pools.contains_key(IDLE));
        assert_eq!(state.retired_pools, retired(&[IDLE]));
        assert_eq!(state.pools[NAMED].consumed, 3);
        assert_eq!(
            state.bookings.keys().collect::<Vec<_>>(),
            [&CapacityBookingId(1)]
        );
        // A late booking finds no pool. Neither the old custodian, extending
        // the pool too late, nor another holder may offer its identity. The
        // kept pool is still its custodian's to revise.
        for (person, key, code) in [
            (OWNER, "late", MovementErrorCode::NotFound),
            (CUSTODIAN, "extend", MovementErrorCode::Conflict),
            (OWNER, "take", MovementErrorCode::Conflict),
            (OWNER, "named-still", MovementErrorCode::Unauthorized),
        ] {
            assert_eq!(run.rejection(person, key), Some(code), "{key}");
        }
    }

    // A save and a continuation taken between the two retirements.
    let mut late = host.reload(&plugins);
    let (checkpoint, hash) = host.canwu.continuation_checkpoint().unwrap();
    let mut continued = CompactedCanwu::from_continuation_checkpoint_json_verified(
        &checkpoint.to_json().unwrap(),
        &hash,
        &plugins,
    )
    .unwrap();

    // The arrival closes the booking. The seven days are long over, so the
    // next settlement, the observer's report wake, retires the pool with the
    // consumption it counted.
    for until in [ARRIVAL, ARRIVAL + 60] {
        let remaining = t(until).checked_sub(continued.time()).unwrap();
        continued.advance_canonical(remaining).unwrap();
    }
    for run in [&mut host, &mut early, &mut late] {
        run.run_until(ARRIVAL);
        assert_eq!(run.state().retired_consumption[NAMED], 3);
        run.run_until(ARRIVAL + 60);
        let state = run.state();
        state.validate().unwrap();
        assert_eq!(state.pools.keys().collect::<Vec<_>>(), ["pool.a"]);
        assert!(state.retired_consumption.is_empty());
        assert_eq!(state.retired_pools, retired(&[IDLE, NAMED]));
    }
    assert_eq!(movement_state(&continued).unwrap().unwrap().1, host.state());
    assert_eq!(continued.checkpoint_hash(), host.canwu.checkpoint_hash());

    // Both identities stay taken in every restored run, and a pool under a
    // new one starts at revision one.
    for run in [&mut host, &mut early, &mut late] {
        run.accept(vec![
            keyed(CUSTODIAN, "again", offer(IDLE, ARRIVAL, 90_000, 4)),
            keyed(OWNER, "again", offer(NAMED, ARRIVAL, 90_000, 4)),
            keyed(OWNER, "new", offer("pool.b", ARRIVAL, 90_000, 4)),
        ]);
        for person in [CUSTODIAN, OWNER] {
            assert_eq!(
                run.rejection(person, "again"),
                Some(MovementErrorCode::Conflict)
            );
        }
        assert_eq!(run.rejection(OWNER, "new"), None);
        assert_eq!(run.state().pools["pool.b"].revision, 1);
    }

    // The restored twins hold the same bytes as the run that was never
    // saved, and exact replay agrees.
    let bytes = host.canwu.snapshot_json().unwrap();
    for (twin, name) in [(&early, "early"), (&late, "late")] {
        let same = twin.canwu.snapshot_json().unwrap() == bytes;
        assert!(same, "the {name} twin's snapshot differs");
    }
    let replayed = Canwu::replay_from_journal(&plugins, &host.canwu.replay_journal()).unwrap();
    assert_eq!(
        movement_state(&replayed).unwrap().unwrap().1.retired_pools,
        retired(&[IDLE, NAMED])
    );
    assert_eq!(replayed.checkpoint_hash(), host.canwu.checkpoint_hash());
}

/// Four times a full set of pools, over a thousand in all. The boundary that
/// admits a set's first commands retires the set before it, and the offers
/// settle in the next one.
#[test]
fn a_run_offers_more_pools_than_it_keeps_at_once() {
    let movement = MovementPlugin::new([]);
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let mut host = Host::new(43, &plugins);
    let bound = MovementLimitsV1::CURRENT.pools_per_runtime;
    let mut twin: Option<Host> = None;
    for round in 0..4_i64 {
        let opens = round * (61 + RETENTION);
        let offers = (0..bound)
            .map(|index| {
                let pool = format!("pool.{round}.{index}");
                (
                    CUSTODIAN,
                    format!("offer.{round}.{index}"),
                    offer(&pool, opens, opens + 60, 1),
                )
            })
            .collect::<Vec<_>>();
        for run in std::iter::once(&mut host).chain(twin.as_mut()) {
            run.run_until(opens);
            for chunk in offers.chunks(64) {
                run.accept(chunk.to_vec());
            }
            let state = run.state();
            assert_eq!(state.pools.len(), bound);
            let current = format!("pool.{round}.");
            assert!(state.pools.keys().all(|id| id.starts_with(&current)));
            // One more is still refused while a full set is live, for want of
            // room under an unused identity, and for good under a retired one.
            run.accept(vec![keyed(
                CUSTODIAN,
                &format!("over.{round}"),
                offer("pool.over", opens, opens + 60, 1),
            )]);
            assert_eq!(
                run.rejection(CUSTODIAN, &format!("over.{round}")),
                Some(MovementErrorCode::LimitExceeded)
            );
            if round > 0 {
                let key = format!("reuse.{round}");
                run.accept(vec![keyed(
                    CUSTODIAN,
                    &key,
                    offer("pool.0.0", opens, opens + 60, 1),
                )]);
                assert_eq!(
                    run.rejection(CUSTODIAN, &key),
                    Some(MovementErrorCode::Conflict)
                );
            }
        }
        if round == 1 {
            twin = Some(host.reload(&plugins));
        }
    }
    assert_eq!(host.state().retired_pools.len(), 3 * bound);
    let twin = twin.unwrap();
    let same = twin.canwu.snapshot_json().unwrap() == host.canwu.snapshot_json().unwrap();
    assert!(same, "the twin's snapshot differs");
}

/// A root may hold a pool identity longer than an offer may name. That pool
/// retires like any other, and the boundaries after it stand. A root that
/// holds a retired identity as a live pool, or one that is not canonical, is
/// refused.
#[test]
fn a_root_keeps_retired_identities_apart_from_live_ones() {
    let movement = MovementPlugin::new([]);
    let plugins: [&dyn SimulationPlugin; 1] = [&movement];
    let long = "x".repeat(MovementLimitsV1::CURRENT.text_bytes + 1);
    let pool = TransportCapacityPoolV1::new(
        long.clone(),
        "boat".to_owned(),
        holder(CUSTODIAN),
        t(0),
        t(60),
        1,
    )
    .unwrap();
    let mut root = MovementState {
        pools: BTreeMap::from([(long.clone(), pool)]),
        ..MovementState::default()
    };
    let mut host = Host {
        canwu: seeded(&root, &plugins).unwrap(),
        next_request: 0,
    };
    host.run_until(61 + RETENTION);
    host.accept(vec![keyed(
        CUSTODIAN,
        "next",
        offer("pool.a", 0, 90_000, 1),
    )]);
    assert_eq!(host.rejection(CUSTODIAN, "next"), None);
    assert_eq!(host.state().retired_pools, retired(&[&long]));
    assert_eq!(host.reload(&plugins).state(), host.state());

    for (identity, message) in [
        (long.as_str(), "retired identities cannot be live"),
        (" pool.a", "a retired pool identity must be canonical"),
    ] {
        root.retired_pools = retired(&[identity]);
        let error = root.validate().unwrap_err();
        assert_eq!(error.code, MovementErrorCode::InvalidState, "{error:?}");
        assert!(error.message.contains(message), "{error:?}");
        let Err(error) = seeded(&root, &plugins) else {
            panic!("a run was built on a root with a misplaced retired identity");
        };
        assert!(error.message.contains(message), "{error:?}");
    }
}
