//! A saved run that drops a refused decision's command attempt is refused
//! (G-121, review r3 R15).
//!
//! The tamper drops the attempt, renumbers the boundary's admission list and
//! cursor to match, and rehashes the boundary chain and the outer
//! commitments, as a deliberate forger would, so only the decision check can
//! catch it. It lives beside the runtime because the boundary hash is not
//! public; `tests/decision_command_archive.rs` keeps the run's archive and
//! restore tests and the other tamper case, which no boundary hash covers.

use super::*;
use crate::{
    Command, CommandAttemptOutcome, DecisionAction, DecisionAttemptOutcome, DecisionAuthority,
    DecisionContext, DecisionControllerBinding, DecisionEvaluation, DecisionIngressRequest,
    DecisionMutation, DecisionOption, DecisionPolicyIdentity, DecisionPolicyKind,
    DecisionTicketDraft, UtilityProfile, WeightedUtilityPolicy,
};
use canwu_core::{CommandRequestId, DecisionRequestId, DecisionTicketId, EntityRef, PersonId};

const CONTROLLER: &str = "warlord-b-ai";

fn policy() -> WeightedUtilityPolicy {
    WeightedUtilityPolicy::new(
        "aid-utility",
        "1",
        UtilityProfile {
            weights: BTreeMap::from([("alliance".to_owned(), 2)]),
        },
    )
}

/// A ticket for the commander whose one option orders the army east.
fn ticket(id: u64, commander: PersonId, command: &Command) -> DecisionTicketDraft {
    DecisionTicketDraft {
        id: DecisionTicketId::new(id),
        definition: "fixture.send-aid".to_owned(),
        decision_maker: EntityRef::Person(commander),
        assigned_controller: CONTROLLER.to_owned(),
        summary: "Send the army east".to_owned(),
        context: DecisionContext::new("fixture.send-aid.v1", serde_json::json!({})),
        options: vec![DecisionOption {
            action: DecisionAction::Command {
                command: serde_json::to_value(command).expect("command value"),
            },
            utility_inputs: BTreeMap::from([("alliance".to_owned(), 50)]),
            ..DecisionOption::new("send-aid", "Send aid")
        }],
        deadline: None,
        parent_ticket: None,
        custody_addressed: None,
    }
}

fn step(simulation: &mut Simulation) {
    simulation
        .step_canonical()
        .expect("boundary settles")
        .expect("a boundary");
}

/// The run of `tests/decision_command_archive.rs`: its last boundary refused
/// ticket 2's resolution (request 30) at the decision level, because a
/// `Cancel` queued ahead of it closed the ticket, so under rule (b) its
/// command 30 is the run's last command attempt, rejected with the
/// decision's refusal.
fn run_with_a_refused_decision() -> Simulation {
    let (mut simulation, ids) = Simulation::demo(1918).expect("demo");
    let command = Command::OrderMovement {
        subject: EntityRef::Army(ids.army),
        destination: ids.eastern_territory,
        cargo: Vec::new(),
    };
    let (now, revision) = (simulation.time(), simulation.revision());
    let mutations = [
        DecisionMutation::RegisterController {
            controller: DecisionControllerBinding::new(
                CONTROLLER,
                DecisionPolicyIdentity::new(DecisionPolicyKind::Utility, "aid-utility", "1"),
                DecisionAuthority::Actor {
                    actor: ids.commander,
                },
            )
            .with_command_subject(EntityRef::Army(ids.army)),
        },
        DecisionMutation::Open {
            ticket: ticket(1, ids.commander, &command),
        },
        DecisionMutation::Open {
            ticket: ticket(2, ids.commander, &command),
        },
    ];
    for (request, mutation) in (1_u64..).zip(mutations) {
        simulation
            .enqueue_decision(
                now,
                0,
                DecisionIngressRequest::new(DecisionRequestId::new(request), revision, mutation),
            )
            .expect("setup decision");
    }
    step(&mut simulation);
    simulation
        .enqueue_decision(
            simulation.time(),
            0,
            DecisionIngressRequest::new(
                DecisionRequestId::new(20),
                simulation.revision(),
                DecisionMutation::Cancel {
                    ticket_id: DecisionTicketId::new(2),
                    expected_version: 1,
                    reason: "withdrawn".to_owned(),
                },
            ),
        )
        .expect("cancel");
    let evaluation = simulation
        .drive_decision(
            simulation.time(),
            0,
            DecisionRequestId::new(30),
            Some(CommandRequestId::new(30)),
            DecisionTicketId::new(2),
            &policy(),
        )
        .expect("drive decision");
    assert!(matches!(evaluation, DecisionEvaluation::Prepared(_)));
    step(&mut simulation);
    assert!(matches!(
        simulation
            .decision_attempt(DecisionRequestId::new(30))
            .map(|attempt| &attempt.outcome),
        Some(DecisionAttemptOutcome::Rejected { .. })
    ));
    let last = simulation
        .command_attempts()
        .last()
        .expect("the refused decision's command attempt");
    assert_eq!(last.request_id, Some(CommandRequestId::new(30)));
    assert!(matches!(
        &last.outcome,
        CommandAttemptOutcome::Rejected { error }
            if error.message.starts_with("decision request 30 was refused before its command: ")
    ));
    simulation
}

/// Dropping a refused decision's command attempt, with the boundary's
/// admission list and cursor renumbered and every hash recomputed to match,
/// is refused (R15).
#[test]
fn a_refused_decision_without_its_command_attempt_is_refused() {
    let simulation = run_with_a_refused_decision();
    Simulation::from_snapshot(simulation.snapshot()).expect("the untampered run restores");
    let mut snapshot = simulation.snapshot();
    let dropped = snapshot
        .command_attempts
        .pop()
        .expect("the refused decision's command attempt");
    snapshot
        .boundaries
        .last_mut()
        .expect("the refusing boundary")
        .admitted_attempts
        .retain(|id| *id != dropped.id);
    snapshot.admitted_attempt_count -= 1;
    rehash_tampered_snapshot(&mut snapshot);
    let Err(error) = Simulation::from_snapshot(snapshot) else {
        panic!("a tampered snapshot is refused");
    };
    assert_eq!(error.code, ErrorCode::InvalidSnapshot);
    assert!(
        error
            .message
            .contains("refused decision command lacks its rejected command attempt"),
        "{}",
        error.message
    );
}
