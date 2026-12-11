//! A run whose decision attempts with nested commands were archived still
//! restores (G-121, review r2 R10).
//!
//! Snapshot validation takes a decision's nested-command expectation from the
//! command journal, which a decision archive never touches, so it no longer
//! needs the decision's resident attempt. One decision is accepted and runs
//! its command; another is refused at the decision level, and under rule (b)
//! records its command as a rejected attempt. Both attempts are archived, and
//! the run then restores from a reconstructed snapshot, its JSON, a portable
//! checkpoint journal, and an exact replay journal. A tampered snapshot shows
//! that validation requires a refused decision's exact refusal; the tamper
//! that drops the command attempt must also rehash the boundary chain, so it
//! lives beside the runtime (`src/runtime/tests/decision_command_tamper.rs`).

use canwu_core::{CommandRequestId, DecisionRequestId, DecisionTicketId, EntityRef, PersonId};
use canwu_sim::{
    Command, CommandAttemptOutcome, DecisionAction, DecisionArchiveBlob, DecisionArchiveProvider,
    DecisionArchiveStore, DecisionArchiveStoreOutcome, DecisionAttemptOutcome, DecisionAuthority,
    DecisionContext, DecisionControllerBinding, DecisionEvaluation, DecisionHistoryKey,
    DecisionHistoryLocation, DecisionIngressRequest, DecisionMutation, DecisionOption,
    DecisionPolicyIdentity, DecisionPolicyKind, DecisionTicketDraft, ErrorCode, Simulation,
    UtilityProfile, WeightedUtilityPolicy,
};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Default)]
struct DecisionStore(RefCell<BTreeMap<String, DecisionArchiveBlob>>);

impl DecisionArchiveProvider for DecisionStore {
    fn load_decision_archive(
        &self,
        locator: &str,
    ) -> Result<Option<DecisionArchiveBlob>, canwu_sim::DecisionError> {
        Ok(self.0.borrow().get(locator).cloned())
    }
}

impl DecisionArchiveStore for DecisionStore {
    fn store_decision_archive(
        &self,
        blob: &DecisionArchiveBlob,
    ) -> Result<DecisionArchiveStoreOutcome, canwu_sim::DecisionError> {
        let locator = blob.content_id()?;
        self.0.borrow_mut().insert(locator, blob.clone());
        Ok(DecisionArchiveStoreOutcome::Stored)
    }
}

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

/// Queues the decision of `ticket` through the utility policy, due now.
fn drive(simulation: &mut Simulation, request: u64, ticket: u64) {
    let evaluation = simulation
        .drive_decision(
            simulation.time(),
            0,
            DecisionRequestId::new(request),
            Some(CommandRequestId::new(request)),
            DecisionTicketId::new(ticket),
            &policy(),
        )
        .expect("drive decision");
    assert!(matches!(evaluation, DecisionEvaluation::Prepared(_)));
}

fn step(simulation: &mut Simulation) {
    simulation
        .step_canonical()
        .expect("boundary settles")
        .expect("a boundary");
}

fn command_outcome(simulation: &Simulation, request: u64) -> Option<&CommandAttemptOutcome> {
    simulation
        .command_attempts()
        .iter()
        .find(|attempt| attempt.request_id == Some(CommandRequestId::new(request)))
        .map(|attempt| &attempt.outcome)
}

/// A run whose last boundary refused ticket 2's resolution (request 30) at
/// the decision level: a `Cancel` queued ahead of it closed the ticket, so
/// under rule (b) its command 30 is the run's last command attempt, rejected
/// with the decision's refusal. Ticket 1 stays open.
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
    drive(&mut simulation, 30, 2);
    step(&mut simulation);
    assert!(matches!(
        simulation
            .decision_attempt(DecisionRequestId::new(30))
            .map(|attempt| &attempt.outcome),
        Some(DecisionAttemptOutcome::Rejected { .. })
    ));
    assert_eq!(
        simulation
            .command_attempts()
            .last()
            .and_then(|attempt| attempt.request_id),
        Some(CommandRequestId::new(30))
    );
    assert!(matches!(
        command_outcome(&simulation, 30),
        Some(CommandAttemptOutcome::Rejected { error })
            if error.message.starts_with("decision request 30 was refused before its command: ")
    ));
    simulation
}

#[test]
fn archived_attempts_of_decisions_with_commands_restore() {
    let mut simulation = run_with_a_refused_decision();

    // Ticket 1's resolution is accepted and its command attempted.
    drive(&mut simulation, 10, 1);
    step(&mut simulation);
    assert!(matches!(
        simulation
            .decision_attempt(DecisionRequestId::new(10))
            .map(|attempt| &attempt.outcome),
        Some(DecisionAttemptOutcome::Accepted { .. })
    ));
    assert!(command_outcome(&simulation, 10).is_some());

    // Archive both decision attempts.
    let mut compact = simulation.into_compacted().expect("compact runtime");
    let keys = [
        DecisionHistoryKey::Attempt(DecisionRequestId::new(10)),
        DecisionHistoryKey::Attempt(DecisionRequestId::new(30)),
    ];
    let prepared = compact
        .prepare_decision_archive(&keys)
        .expect("prepare attempt archive");
    let store = DecisionStore::default();
    for blob in &prepared.blobs {
        store
            .store_decision_archive(blob)
            .expect("store decision blob");
    }
    compact
        .commit_decision_archive(&prepared, &store)
        .expect("queue archive commit");
    compact
        .step_canonical()
        .expect("settle archive commit")
        .expect("archive boundary");
    for key in &keys {
        assert!(matches!(
            compact.decision_history_location(key),
            DecisionHistoryLocation::Archived { .. }
        ));
    }
    let checkpoint_hash = compact
        .checkpoint()
        .expect("checkpoint")
        .state
        .checkpoint_hash;

    // Every restore path validates the reconstructed snapshot.
    let snapshot = compact
        .snapshot_with_segments(Vec::new())
        .expect("a snapshot with archived decision attempts validates");
    let restored =
        Simulation::from_snapshot_json(&serde_json::to_string(&snapshot).expect("snapshot json"))
            .expect("the snapshot JSON restores");
    assert_eq!(restored.checkpoint_hash(), checkpoint_hash);
    let bundle = restored.checkpoint_journal().expect("portable save");
    let reloaded = Simulation::from_checkpoint_journal(bundle).expect("the portable save restores");
    assert_eq!(reloaded.checkpoint_hash(), checkpoint_hash);
    let journal = compact
        .replay_journal_with_segments(Vec::new())
        .expect("exact replay journal");
    let replayed = Simulation::replay_from_journal(&[], &journal).expect("exact replay");
    assert_eq!(replayed.checkpoint_hash(), checkpoint_hash);
}

/// Asserts that the tampered snapshot is refused with `message`.
fn assert_refused(snapshot: canwu_sim::SimulationSnapshot, message: &str) {
    let Err(error) = Simulation::from_snapshot(snapshot) else {
        panic!("a tampered snapshot is refused");
    };
    assert_eq!(error.code, ErrorCode::InvalidSnapshot);
    assert!(error.message.contains(message), "{}", error.message);
}

/// A refused decision's command attempt whose error is not its decision's
/// refusal is refused (R15).
#[test]
fn a_refused_decision_command_with_another_error_is_refused() {
    let simulation = run_with_a_refused_decision();
    let mut snapshot = simulation.snapshot();
    let attempt = snapshot
        .command_attempts
        .last_mut()
        .expect("the refused decision's command attempt");
    let CommandAttemptOutcome::Rejected { error } = &mut attempt.outcome else {
        panic!("the refused decision's command is rejected");
    };
    error.message.push_str(" (altered)");
    assert_refused(
        snapshot,
        "refused decision command attempt disagrees with its decision's refusal",
    );
}
