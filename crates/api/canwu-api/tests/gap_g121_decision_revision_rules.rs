//! Gap G-121: the two revision rules for decision ingress.
//!
//! Rule (a): a decision may name a revision ahead of the current one only
//! when it is due at the current instant; ahead for a later instant it is
//! refused at enqueue and nothing is queued. Rule (b): a decision that
//! carries a nested command takes one revision even when it is refused at the
//! decision level, because its command is recorded as a rejected attempt; an
//! unavailable issuer is recorded as `IssuerUnavailable`.

use canwu_api::{
    BoundaryContext, BoundaryDirective, BoundaryId, BoundaryPhase, BoundaryProposal,
    BoundaryRequest, BoundarySystemContract, Canwu, CanwuError, Command, CommandAttemptOutcome,
    CommandAuthority, CommandEnvelope, CommandRequest, CommandRequestId, CustodyState,
    DECISION_REVISION_MISALIGNED, DecisionAction, DecisionAttemptErrorCode, DecisionAttemptOutcome,
    DecisionAuthority, DecisionContext, DecisionControllerBinding, DecisionIngressRequest,
    DecisionMutation, DecisionOption, DecisionOrigin, DecisionPolicyIdentity, DecisionPolicyKind,
    DecisionRequestId, DecisionTicketDraft, DecisionTicketId, EntityRef, ErrorCode, EvidenceRef,
    Issuer, LifeState, PersonAvailability, PersonDraft, PersonId, PersonPlacement, PluginRegistrar,
    PolicyDecision, SimDuration, SimTime, SimulationPlugin, SimulationView, StateKey,
    StateVisibility, SystemCadence,
};
use serde_json::json;

fn controller(id: &str) -> DecisionControllerBinding {
    let ids = Canwu::demo_ids();
    DecisionControllerBinding::new(
        id,
        DecisionPolicyIdentity::new(DecisionPolicyKind::Utility, "court-utility", "1"),
        DecisionAuthority::Actor {
            actor: ids.observer,
        },
    )
    .with_command_subject(EntityRef::Army(ids.army))
}

#[test]
fn a_revision_ahead_is_queued_only_for_a_decision_due_now() {
    let mut canwu = Canwu::demo(1918).expect("demo");
    let ahead = canwu.revision() + 1;
    let request = DecisionIngressRequest::new(
        DecisionRequestId::new(1),
        ahead,
        DecisionMutation::RegisterController {
            controller: controller("court"),
        },
    );
    let pending = canwu.pending_ingress().count();

    // Ahead, for a later instant: refused, nothing queued.
    let error = canwu
        .enqueue_decision(canwu.time() + SimDuration::days(1), 0, request.clone())
        .expect_err("an ahead revision for a later instant");
    assert_eq!(error.code, ErrorCode::SimulationRevisionConflict);
    assert!(
        error
            .message
            .contains("a revision ahead is queued only for a decision due now"),
        "{}",
        error.message
    );
    assert_eq!(canwu.pending_ingress().count(), pending);

    // The same request due now is queued; admission alone then decides, and
    // with no step before it the run is still a revision short.
    canwu
        .enqueue_decision(canwu.time(), 0, request)
        .expect("an ahead revision for a decision due now queues");
    assert_eq!(canwu.pending_ingress().count(), pending + 1);
    canwu
        .step_canonical()
        .expect("boundary")
        .expect("a boundary");
    assert!(matches!(
        canwu
            .decision_attempt(DecisionRequestId::new(1))
            .map(|attempt| &attempt.outcome),
        Some(DecisionAttemptOutcome::Rejected {
            code: DecisionAttemptErrorCode::SimulationRevisionConflict,
            message,
        }) if message.contains(DECISION_REVISION_MISALIGNED)
    ));
}

fn capture_observer(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let observer = Canwu::demo_ids().observer;
    if view.person_availability(observer)?.is_some() {
        return Ok(BoundaryProposal::default());
    }
    Ok(BoundaryProposal {
        directives: vec![BoundaryDirective::SetPersonAvailability {
            person: observer,
            availability: PersonAvailability::new(
                LifeState::Alive,
                CustodyState::Captive,
                view.time(),
            ),
            summary: "Raiders captured the observer".to_owned(),
        }],
        ..BoundaryProposal::default()
    })
}

/// Captures the observer, the court controller's authority person.
struct CapturePlugin;

impl SimulationPlugin for CapturePlugin {
    fn name(&self) -> &'static str {
        "fixture-g121-capture"
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "0000000000000000000000000000000000000000000000000000000000000121"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut contract = BoundarySystemContract::new(
            "capture",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        contract.reads = vec![StateKey::core_person_availability()];
        contract.writes = vec![StateKey::core_person_availability()];
        contract.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(contract, capture_observer)
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_decision_refused_for_an_unavailable_issuer_records_its_command_as_issuer_unavailable() {
    let ids = Canwu::demo_ids();
    let capture = CapturePlugin;
    let mut canwu = Canwu::demo(1212).expect("demo");
    canwu.register_plugin(&capture).expect("capture plugin");
    let command = Command::OrderMovement {
        subject: EntityRef::Army(ids.army),
        destination: ids.eastern_territory,
        cargo: Vec::new(),
    };
    let (now, revision) = (canwu.time(), canwu.revision());
    let ticket = DecisionTicketDraft {
        id: DecisionTicketId::new(1),
        definition: "fixture.send-aid".to_owned(),
        decision_maker: EntityRef::Person(ids.commander),
        assigned_controller: "court".to_owned(),
        summary: "Send the army east".to_owned(),
        context: DecisionContext::new("fixture.send-aid.v1", json!({})),
        options: vec![DecisionOption {
            action: DecisionAction::Command {
                command: serde_json::to_value(&command).expect("command value"),
            },
            ..DecisionOption::new("send-aid", "Send aid")
        }],
        deadline: None,
        parent_ticket: None,
        custody_addressed: None,
    };
    for (request, mutation) in [
        (
            1,
            DecisionMutation::RegisterController {
                controller: controller("court"),
            },
        ),
        (2, DecisionMutation::Open { ticket }),
    ] {
        canwu
            .enqueue_decision(
                now,
                0,
                DecisionIngressRequest::new(DecisionRequestId::new(request), revision, mutation),
            )
            .expect("setup decision");
    }
    canwu.step_canonical().expect("intake").expect("boundary");

    // The court's authority person is captured.
    canwu
        .settle_boundary(
            BoundaryRequest::at(SimTime::EPOCH + SimDuration::days(1))
                .with_cadence(SystemCadence::Daily),
        )
        .expect("capture boundary");

    // The court resolves anyway; its decision is refused for its captured
    // authority person, and its command is recorded as a rejected attempt.
    let now = canwu.time();
    let before = canwu.revision();
    let command_request = CommandRequestId::new(20);
    canwu
        .enqueue_decision(
            now,
            0,
            DecisionIngressRequest::new(
                DecisionRequestId::new(20),
                before,
                DecisionMutation::Resolve {
                    ticket_id: DecisionTicketId::new(1),
                    expected_version: 1,
                    controller_id: "court".to_owned(),
                    policy: DecisionPolicyIdentity::new(
                        DecisionPolicyKind::Utility,
                        "court-utility",
                        "1",
                    ),
                    decision: PolicyDecision::selected("send-aid", "Send the army east"),
                    command_request_id: Some(command_request),
                },
            )
            .with_command(CommandRequest::new(
                command_request,
                before,
                CommandEnvelope::new(Issuer::Ai("court".to_owned()), command)
                    .with_authority(CommandAuthority {
                        decision_origin: DecisionOrigin::Actor {
                            actor: ids.observer,
                        },
                        seat_id: None,
                        permission_profile_id: None,
                        command_subject: Some(EntityRef::Army(ids.army)),
                    })
                    .at_time(now),
            )),
        )
        .expect("resolution");
    canwu.step_canonical().expect("decision").expect("boundary");
    assert!(matches!(
        canwu
            .decision_attempt(DecisionRequestId::new(20))
            .map(|attempt| &attempt.outcome),
        Some(DecisionAttemptOutcome::Rejected {
            code: DecisionAttemptErrorCode::IssuerUnavailable,
            ..
        })
    ));
    let attempt = canwu
        .command_attempts()
        .iter()
        .find(|attempt| attempt.request_id == Some(command_request))
        .expect("the refused decision's command attempt");
    assert_eq!(attempt.revision_before, before);
    let CommandAttemptOutcome::Rejected { error } = &attempt.outcome else {
        panic!("the refused decision's command is rejected");
    };
    assert_eq!(error.code, ErrorCode::IssuerUnavailable);
    assert!(
        error
            .message
            .starts_with("decision request 20 was refused before its command: "),
        "{}",
        error.message
    );
    assert!(canwu.commands().is_empty());
    // One revision for the command attempt and one for the boundary.
    assert_eq!(canwu.revision(), before + 2);

    // Save/load and exact replay reproduce the refusal.
    let snapshot = canwu.snapshot();
    let json = serde_json::to_string(&snapshot).expect("snapshot json");
    let restored = Canwu::from_snapshot_json_with_plugins(&json, &[&capture]).expect("restore");
    assert_eq!(restored.snapshot(), snapshot);
    let replayed =
        Canwu::replay_from_journal(&[&capture], &canwu.replay_journal()).expect("exact replay");
    assert_eq!(replayed.snapshot(), snapshot);
}

/// The first engine-allocated person ID follows every initial person.
fn first_runtime_person() -> PersonId {
    let ids = Canwu::demo_ids();
    PersonId::new(ids.commander.get().max(ids.observer.get()) + 1)
}

/// Creates the first runtime person at the first daily boundary.
fn propose_birth(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    if view.person(first_runtime_person())?.is_some() {
        return Ok(BoundaryProposal::default());
    }
    let ids = Canwu::demo_ids();
    Ok(BoundaryProposal {
        directives: vec![BoundaryDirective::CreatePerson {
            draft: PersonDraft {
                name: "Child of the house".to_owned(),
                placement: Some(PersonPlacement {
                    government: ids.government,
                    current_location: ids.central_territory,
                }),
                roles: vec!["heir".to_owned()],
                availability: PersonAvailability::new(
                    LifeState::Alive,
                    CustodyState::Free,
                    view.time(),
                ),
                provenance: EvidenceRef::Boundary(BoundaryId::new(1)),
            },
            correlation: "heir".to_owned(),
            summary: "A child was born to the ruling house".to_owned(),
        }],
        ..BoundaryProposal::default()
    })
}

/// Creates one person at the first daily boundary.
struct BirthPlugin;

impl SimulationPlugin for BirthPlugin {
    fn name(&self) -> &'static str {
        "fixture-g121-birth"
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "0000000000000000000000000000000000000000000000000000000000000122"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut births = BoundarySystemContract::new(
            "births",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::Daily,
        );
        births.reads = vec![StateKey::core_people()];
        births.writes = vec![StateKey::core_people()];
        registrar.register_boundary_system(births, propose_birth)
    }
}

/// A refused decision whose nested command names a person created only
/// later records the command's own authority error, as admission saw it; the
/// run then restores although that person exists by the save (review r3
/// R14).
#[test]
#[allow(clippy::too_many_lines)]
fn a_refused_decision_naming_a_later_person_restores() {
    let ids = Canwu::demo_ids();
    let heir = first_runtime_person();
    let births = BirthPlugin;
    let mut canwu = Canwu::demo(1212).expect("demo");
    canwu.register_plugin(&births).expect("birth plugin");
    let command = Command::OrderMovement {
        subject: EntityRef::Army(ids.army),
        destination: ids.eastern_territory,
        cargo: Vec::new(),
    };
    let (now, revision) = (canwu.time(), canwu.revision());
    let ticket = DecisionTicketDraft {
        id: DecisionTicketId::new(1),
        definition: "fixture.send-aid".to_owned(),
        decision_maker: EntityRef::Person(ids.commander),
        assigned_controller: "court".to_owned(),
        summary: "Send the army east".to_owned(),
        context: DecisionContext::new("fixture.send-aid.v1", json!({})),
        options: vec![DecisionOption {
            action: DecisionAction::Command {
                command: serde_json::to_value(&command).expect("command value"),
            },
            ..DecisionOption::new("send-aid", "Send aid")
        }],
        deadline: None,
        parent_ticket: None,
        custody_addressed: None,
    };
    for (request, mutation) in [
        (
            1,
            DecisionMutation::RegisterController {
                controller: controller("court"),
            },
        ),
        (2, DecisionMutation::Open { ticket }),
    ] {
        canwu
            .enqueue_decision(
                now,
                0,
                DecisionIngressRequest::new(DecisionRequestId::new(request), revision, mutation),
            )
            .expect("setup decision");
    }
    canwu.step_canonical().expect("intake").expect("boundary");
    assert!(!canwu.entity_exists(&EntityRef::Person(heir)));

    // The court resolves at a ticket version it does not have, and its nested
    // command names the unborn heir as its decision origin.
    let before = canwu.revision();
    let command_request = CommandRequestId::new(20);
    canwu
        .enqueue_decision(
            now,
            0,
            DecisionIngressRequest::new(
                DecisionRequestId::new(20),
                before,
                DecisionMutation::Resolve {
                    ticket_id: DecisionTicketId::new(1),
                    expected_version: 2,
                    controller_id: "court".to_owned(),
                    policy: DecisionPolicyIdentity::new(
                        DecisionPolicyKind::Utility,
                        "court-utility",
                        "1",
                    ),
                    decision: PolicyDecision::selected("send-aid", "Send the army east"),
                    command_request_id: Some(command_request),
                },
            )
            .with_command(CommandRequest::new(
                command_request,
                before,
                CommandEnvelope::new(Issuer::Ai("court".to_owned()), command)
                    .with_authority(CommandAuthority {
                        decision_origin: DecisionOrigin::Actor { actor: heir },
                        seat_id: None,
                        permission_profile_id: None,
                        command_subject: Some(EntityRef::Army(ids.army)),
                    })
                    .at_time(now),
            )),
        )
        .expect("resolution");
    canwu.step_canonical().expect("decision").expect("boundary");
    assert!(matches!(
        canwu
            .decision_attempt(DecisionRequestId::new(20))
            .map(|attempt| &attempt.outcome),
        Some(DecisionAttemptOutcome::Rejected {
            code: DecisionAttemptErrorCode::VersionConflict,
            ..
        })
    ));
    let CommandAttemptOutcome::Rejected { error } = &canwu
        .command_attempts()
        .iter()
        .find(|attempt| attempt.request_id == Some(command_request))
        .expect("the refused decision's command attempt")
        .outcome
    else {
        panic!("the refused decision's command is rejected");
    };
    assert_eq!(error.code, ErrorCode::InvalidAuthority);
    assert!(
        !error.message.starts_with("decision request 20 was refused"),
        "{}",
        error.message
    );

    // The heir is born at the next daily boundary.
    canwu
        .settle_boundary(
            BoundaryRequest::at(SimTime::EPOCH + SimDuration::days(1))
                .with_cadence(SystemCadence::Daily),
        )
        .expect("birth boundary");
    assert!(canwu.entity_exists(&EntityRef::Person(heir)));

    // Every save path restores the run.
    let json = canwu.snapshot_json().expect("snapshot json");
    let restored = Canwu::from_snapshot_json_with_plugins(&json, &[&births]).expect("restore");
    assert_eq!(restored.checkpoint_hash(), canwu.checkpoint_hash());
    let bundle = canwu.checkpoint_journal().expect("portable save");
    let reloaded =
        Canwu::from_checkpoint_journal_with_plugins(bundle, &[&births]).expect("portable restore");
    assert_eq!(reloaded.checkpoint_hash(), canwu.checkpoint_hash());
    let replayed =
        Canwu::replay_from_journal(&[&births], &canwu.replay_journal()).expect("exact replay");
    assert_eq!(replayed.checkpoint_hash(), canwu.checkpoint_hash());
}
