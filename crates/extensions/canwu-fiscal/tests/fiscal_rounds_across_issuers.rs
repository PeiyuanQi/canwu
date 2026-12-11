//! Several issuers' fiscal decisions on one instant settle in one round
//! (G-121).
//!
//! Four offices each decide through a controller of their own, as the
//! institution with its principal responsible, and each issues its day's
//! batch as the nested command of its own decision. Queued for one instant in
//! order, each naming the revision after the one before it, the four
//! decisions are admitted in one boundary and their batches settle in the
//! next, at the same instant: the ledgers (revisions and contents), offices,
//! jurisdictions, and settled actions are those the same decisions leave
//! when each takes its own round, in the same order. A batch refused at
//! admission is a recorded command rejection that still takes its revision,
//! so the decisions after it are admitted; an entry stale at settlement is a
//! rejected outcome; neither holds the others back. A decision refused
//! before its command still takes its revision, through its command's
//! recorded rejection, so the decisions after it are admitted too. A step
//! the chain did not count misaligns it: every decision of it is refused with
//! a reason that names the cause, none of their commands runs, and a resend
//! with fresh request IDs settles. A queued chain survives a snapshot save
//! and a continuation checkpoint, and the run replays exactly.

mod support;

use canwu_api::{
    BoundaryReceipt, Canwu, Command, CommandAttemptOutcome, CommandAuthority, CommandEnvelope,
    CommandRequest, CommandRequestId, CompactedCanwu, DECISION_REVISION_MISALIGNED, DecisionAction,
    DecisionAttemptErrorCode, DecisionAttemptOutcome, DecisionAuthority, DecisionContext,
    DecisionControllerBinding, DecisionIngressRequest, DecisionMutation, DecisionOption,
    DecisionOrigin, DecisionPolicyIdentity, DecisionPolicyKind, DecisionRequestId,
    DecisionTicketDraft, DecisionTicketId, EntityRef, ErrorCode, Issuer, OrganizationId, PersonId,
    PolicyDecision, Scenario, SimDuration, SimTime, SimulationGranularity, canonical_hash,
};
use canwu_fiscal::{
    FiscalActionBatch, FiscalActionDisposition, FiscalAdoptionStage, FiscalAdoptionState,
    FiscalAuthorityBinding, FiscalMechanism, FiscalScopeBinding, FiscalSettledAction,
    fiscal_action_command,
};
use std::collections::BTreeMap;
use support::{
    DEPUTY, Fixture, GRANARY_AUTHORITY, GRANARY_PRINCIPAL, GRANARY_SCOPE, PRINCIPAL, RULE,
    SUCCESSOR, TREASURY_AUTHORITY, admission_rejection, assessment, enqueue_requests, fiscal_state,
    granary, outcome, scenario, sealed_fiscal_state, settled_at, treasury, treasury_scope,
};

const CYCLE: &str = "2026";
const MINT_AUTHORITY: &str = "authority.mint";
const MINT_SCOPE: &str = "scope.mint.0";
const SALT_AUTHORITY: &str = "authority.salt";
const SALT_SCOPE: &str = "scope.salt.0";

fn mint() -> EntityRef {
    EntityRef::Organization(OrganizationId::new(3))
}

fn salt() -> EntityRef {
    EntityRef::Organization(OrganizationId::new(4))
}

/// One issuing office: the controller that decides for it, the institution,
/// its principal, its authority binding, and the scope it assesses.
struct Office {
    controller: &'static str,
    institution: EntityRef,
    principal: PersonId,
    binding: &'static str,
    scope: String,
}

/// The four offices, in the canonical order their decisions are queued in.
fn offices() -> [Office; 4] {
    [
        Office {
            controller: "office.treasury",
            institution: treasury(),
            principal: PRINCIPAL,
            binding: TREASURY_AUTHORITY,
            scope: treasury_scope(0),
        },
        Office {
            controller: "office.granary",
            institution: granary(),
            principal: GRANARY_PRINCIPAL,
            binding: GRANARY_AUTHORITY,
            scope: GRANARY_SCOPE.to_owned(),
        },
        Office {
            controller: "office.mint",
            institution: mint(),
            principal: DEPUTY,
            binding: MINT_AUTHORITY,
            scope: MINT_SCOPE.to_owned(),
        },
        Office {
            controller: "office.salt",
            institution: salt(),
            principal: SUCCESSOR,
            binding: SALT_AUTHORITY,
            scope: SALT_SCOPE.to_owned(),
        },
    ]
}

/// The fixture's treasury and granary, and a mint and a salt office, each
/// with one operational scope and its own principal.
fn four_offices() -> Scenario {
    let mut scenario = scenario(|state| {
        for office in offices().into_iter().skip(2) {
            state.add_authority_binding(FiscalAuthorityBinding {
                id: office.binding.to_owned(),
                institution: office.institution.clone(),
                authorized_actor: Some(office.principal),
                acting_actor: None,
                authority_basis: None,
                rebound_by: None,
            });
            state.add_scope(FiscalScopeBinding {
                id: office.scope.clone(),
                institution: office.institution,
                jurisdiction_id: "region.a".to_owned(),
                subject_scope: "registered_land".to_owned(),
                mechanism: FiscalMechanism::LandTax,
                authoritative_granularity: SimulationGranularity::Aggregate,
            });
            state
                .add_adoption(FiscalAdoptionState {
                    id: office.scope.replacen("scope", "adopt", 1),
                    rule_id: RULE.to_owned(),
                    scope_binding_id: office.scope,
                    stage: FiscalAdoptionStage::Implemented,
                    generation: 1,
                    changed_at: SimTime::EPOCH,
                    source_action_id: None,
                })
                .expect("adoption of a known scope");
        }
    });
    scenario.entities.extend([mint(), salt()]);
    scenario
}

/// Settles every boundary due now, without advancing the clock.
fn round(canwu: &mut Canwu) -> Vec<BoundaryReceipt> {
    canwu
        .advance_canonical(SimDuration::ZERO)
        .expect("fixture boundaries")
}

fn policy(controller: &str) -> DecisionPolicyIdentity {
    DecisionPolicyIdentity::new(DecisionPolicyKind::Human, controller, "1")
}

/// Registers each office's controller, then opens one ticket per office
/// that offers its command; registrations and openings carry no command, so
/// each takes one boundary for all four.
fn open_tickets(canwu: &mut Canwu, commands: &[Command; 4]) {
    for (request, office) in (1..).zip(offices()) {
        canwu
            .enqueue_decision(
                canwu.time(),
                0,
                DecisionIngressRequest::new(
                    DecisionRequestId::new(request),
                    canwu.revision(),
                    DecisionMutation::RegisterController {
                        controller: DecisionControllerBinding::new(
                            office.controller,
                            policy(office.controller),
                            DecisionAuthority::Institution {
                                institution: office.institution.clone(),
                                responsible_actor: Some(office.principal),
                            },
                        )
                        .with_command_subject(office.institution),
                    },
                ),
            )
            .expect("controller registration");
    }
    round(canwu);
    let now = canwu.time();
    for ((ticket, office), command) in (1_u64..).zip(offices()).zip(commands) {
        canwu
            .enqueue_decision(
                now,
                0,
                DecisionIngressRequest::new(
                    DecisionRequestId::new(ticket * 10),
                    canwu.revision(),
                    DecisionMutation::Open {
                        ticket: DecisionTicketDraft {
                            id: DecisionTicketId::new(ticket),
                            definition: "fixture.fiscal-day".to_owned(),
                            decision_maker: office.institution,
                            assigned_controller: office.controller.to_owned(),
                            summary: "Issue the day's fiscal actions".to_owned(),
                            context: DecisionContext::new("fixture.day.v1", serde_json::json!({})),
                            options: vec![DecisionOption {
                                action: DecisionAction::Command {
                                    command: serde_json::to_value(command).expect("command option"),
                                },
                                ..DecisionOption::new("act", "Issue the fiscal actions")
                            }],
                            deadline: Some(now + SimDuration::days(1)),
                            parent_ticket: None,
                            custody_addressed: None,
                        },
                    },
                ),
            )
            .expect("ticket");
    }
    round(canwu);
}

/// What a resolution names besides its office, command, and revision: the
/// ticket version it expects and the send it belongs to. A resend uses
/// fresh decision and command request IDs, and the resolution's
/// `command_request_id` names the new command request.
#[derive(Clone, Copy)]
struct Send {
    version: u64,
    send: u64,
}

/// The first send of each resolution, at the ticket's version.
const FIRST: Send = Send {
    version: 1,
    send: 0,
};

/// The office's resolution of its ticket as the given send, selecting its
/// command, guarded by `revision`.
fn resolution_as(
    canwu: &Canwu,
    ticket: u64,
    office: Office,
    command: Command,
    revision: u64,
    Send { version, send }: Send,
) -> DecisionIngressRequest {
    let command_request = CommandRequestId::new(1_000_000 + send * 1_000 + ticket);
    DecisionIngressRequest::new(
        DecisionRequestId::new(send * 1_000 + ticket * 10 + 1),
        revision,
        DecisionMutation::Resolve {
            ticket_id: DecisionTicketId::new(ticket),
            expected_version: version,
            controller_id: office.controller.to_owned(),
            policy: policy(office.controller),
            decision: PolicyDecision::selected("act", "The day's actions are issued"),
            command_request_id: Some(command_request),
        },
    )
    .with_command(CommandRequest::new(
        command_request,
        revision,
        CommandEnvelope::new(Issuer::Human(office.controller.to_owned()), command)
            .with_authority(CommandAuthority {
                decision_origin: DecisionOrigin::Institution {
                    institution: office.institution.clone(),
                    responsible_actor: Some(office.principal),
                },
                seat_id: None,
                permission_profile_id: None,
                command_subject: Some(office.institution),
            })
            .at_time(canwu.time()),
    ))
}

/// Each office decides in its own round, one after another at this instant.
fn decide_in_rounds(canwu: &mut Canwu, commands: &[Command; 4]) {
    decide_in_rounds_as(canwu, commands, [FIRST; 4]);
}

/// As [`decide_in_rounds`], each office's resolution as the given send.
fn decide_in_rounds_as(canwu: &mut Canwu, commands: &[Command; 4], sends: [Send; 4]) {
    for (((ticket, office), command), send) in (1_u64..).zip(offices()).zip(commands).zip(sends) {
        let request = resolution_as(
            canwu,
            ticket,
            office,
            command.clone(),
            canwu.revision(),
            send,
        );
        canwu
            .enqueue_decision(canwu.time(), 0, request)
            .expect("resolution");
        round(canwu);
    }
}

/// Queues every office's decision for this instant, in order, each naming
/// the revision after the one before it.
fn queue_chain(canwu: &mut Canwu, commands: &[Command; 4]) {
    queue_chain_as(canwu, commands, [FIRST; 4]);
}

/// As [`queue_chain`], each office's resolution as the given send.
fn queue_chain_as(canwu: &mut Canwu, commands: &[Command; 4], sends: [Send; 4]) {
    let revision = canwu.revision();
    for ((((offset, ticket), office), command), send) in (0_u64..)
        .zip(1_u64..)
        .zip(offices())
        .zip(commands)
        .zip(sends)
    {
        let request = resolution_as(
            canwu,
            ticket,
            office,
            command.clone(),
            revision + offset,
            send,
        );
        canwu
            .enqueue_decision(canwu.time(), 0, request)
            .expect("a resolution ahead of the current revision queues");
    }
}

/// Each office's decision outcome for the given send, in office order.
fn decision_outcomes(canwu: &Canwu, send: u64) -> Vec<Option<DecisionAttemptOutcome>> {
    (1_u64..=4)
        .map(|ticket| {
            canwu
                .decision_attempt(DecisionRequestId::new(send * 1_000 + ticket * 10 + 1))
                .map(|attempt| attempt.outcome.clone())
        })
        .collect()
}

/// The ID of the command attempt recorded for a command request.
fn attempt_of(canwu: &Canwu, request: u64) -> u64 {
    canwu
        .command_attempts()
        .iter()
        .find(|attempt| attempt.request_id == Some(CommandRequestId::new(request)))
        .map(|attempt| attempt.id.get())
        .expect("a recorded command attempt")
}

/// Queues, due now and before any decision, a tracked assessment of the
/// treasury's second scope, which none of the four offices touches: a step
/// that a chain queued at the current revision does not count.
fn queue_unrelated_step(canwu: &mut Canwu) {
    let unrelated = assessment(
        "treasury.unrelated",
        TREASURY_AUTHORITY,
        &treasury_scope(1),
        CYCLE,
    )
    .current(&*canwu);
    enqueue_requests(canwu, &[(PRINCIPAL, unrelated)]);
}

/// Each scope's ledger revision and a digest of its whole ledger record.
fn ledger_digests(canwu: &Canwu) -> BTreeMap<String, (u64, String)> {
    fiscal_state(canwu)
        .ledgers
        .into_iter()
        .map(|(scope, ledger)| {
            let digest = canonical_hash("canwu.fiscal.test.ledger.v1", &ledger).expect("digest");
            (scope, (ledger.revision, digest))
        })
        .collect()
}

/// Asserts that two runs hold the same ledgers, offices, jurisdictions, and
/// settled actions.
fn assert_same_books(one_round: &Canwu, rounds: &Canwu) {
    assert_eq!(ledger_digests(one_round), ledger_digests(rounds));
    let (one, many) = (fiscal_state(one_round), fiscal_state(rounds));
    assert_eq!(one.offices, many.offices);
    assert_eq!(one.jurisdictions, many.jurisdictions);
    assert_eq!(
        FiscalSettledAction::from_events(one_round.events()),
        FiscalSettledAction::from_events(rounds.events())
    );
}

/// Each office's command: one assessment of its scope, against its ledger's
/// revision now.
fn day_commands(canwu: &Canwu) -> [Command; 4] {
    offices().map(|office| {
        let batch = assessment(
            &format!("{}.0", office.controller),
            office.binding,
            &office.scope,
            CYCLE,
        )
        .current(canwu);
        fiscal_action_command(&batch).expect("batch command")
    })
}

#[test]
fn four_issuers_decisions_settle_in_one_boundary_as_in_four_rounds() {
    let fixture = Fixture::new();

    let mut rounds = fixture.runtime(four_offices());
    let commands = day_commands(&rounds);
    open_tickets(&mut rounds, &commands);
    decide_in_rounds(&mut rounds, &commands);

    let mut canwu = fixture.runtime(four_offices());
    assert_eq!(day_commands(&canwu), commands);
    open_tickets(&mut canwu, &commands);
    queue_chain(&mut canwu, &commands);

    // A queued chain saves and restores with the run, from a snapshot and
    // from a continuation checkpoint.
    let mut restored = Canwu::from_snapshot_json_with_plugins(
        &canwu.snapshot_json().expect("snapshot"),
        &fixture.plugins(),
    )
    .expect("restored run");
    let (checkpoint, hash) = canwu
        .continuation_checkpoint()
        .expect("a continuation checkpoint of the queued chain");
    let mut continued = CompactedCanwu::from_continuation_checkpoint_verified(
        checkpoint,
        &hash,
        &fixture.plugins(),
    )
    .expect("the save of a queued chain restores");
    assert_eq!(continued.checkpoint_hash(), canwu.checkpoint_hash());

    // One boundary admits the four decisions and their commands, the next,
    // at the same instant, settles the four batches.
    let at = canwu.time();
    assert_eq!(round(&mut canwu).len(), 2);
    assert_eq!(canwu.time(), at);
    for ticket in 1_u64..=4 {
        assert!(
            matches!(
                canwu
                    .decision_attempt(DecisionRequestId::new(ticket * 10 + 1))
                    .map(|attempt| &attempt.outcome),
                Some(DecisionAttemptOutcome::Accepted { .. })
            ),
            "decision {ticket}"
        );
    }
    for office in offices() {
        let action = format!("{}.0", office.controller);
        assert_eq!(
            outcome(&canwu, &action).map(|settled| settled.disposition),
            Some(FiscalActionDisposition::Applied),
            "{action}"
        );
        assert_eq!(settled_at(&canwu, &action), at);
    }
    assert_same_books(&canwu, &rounds);

    assert_eq!(round(&mut restored).len(), 2);
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        canwu.snapshot_json().expect("snapshot")
    );
    assert_eq!(
        continued
            .advance_canonical(SimDuration::ZERO)
            .expect("the continued run's boundaries")
            .len(),
        2
    );
    assert_eq!(continued.checkpoint_hash(), canwu.checkpoint_hash());
    assert_eq!(
        sealed_fiscal_state(&continued).ledgers,
        fiscal_state(&canwu).ledgers
    );
    fixture.assert_restore_and_replay(&canwu);
}

#[test]
fn a_decision_refused_before_its_command_takes_its_revision_and_the_others_settle() {
    let fixture = Fixture::new();
    // The granary resolves against a ticket version it does not have, so its
    // decision is refused before its command is admitted.
    let mut sends = [FIRST; 4];
    sends[1] = Send {
        version: 2,
        send: 0,
    };

    let mut rounds = fixture.runtime(four_offices());
    let commands = day_commands(&rounds);
    open_tickets(&mut rounds, &commands);
    decide_in_rounds_as(&mut rounds, &commands, sends);

    let mut canwu = fixture.runtime(four_offices());
    open_tickets(&mut canwu, &commands);
    let start = canwu.revision();
    queue_chain_as(&mut canwu, &commands, sends);
    assert_eq!(round(&mut canwu).len(), 2);

    // The refused decision records its command as a rejected attempt, which
    // takes the revision the decision named, so the next is admitted.
    let outcomes = decision_outcomes(&canwu, 0);
    assert!(
        matches!(
            &outcomes[1],
            Some(DecisionAttemptOutcome::Rejected {
                code: DecisionAttemptErrorCode::VersionConflict,
                ..
            })
        ),
        "the granary's decision: {:?}",
        outcomes[1]
    );
    for ticket in [0, 2, 3] {
        assert!(
            matches!(
                &outcomes[ticket],
                Some(DecisionAttemptOutcome::Accepted { .. })
            ),
            "decision {ticket}: {:?}",
            outcomes[ticket]
        );
    }
    let refused = canwu
        .command_attempts()
        .iter()
        .find(|attempt| attempt.request_id == Some(CommandRequestId::new(1_000_002)))
        .expect("the granary's command attempt");
    assert_eq!(refused.revision_before, start + 1);
    assert!(matches!(
        &refused.outcome,
        CommandAttemptOutcome::Rejected { error } if error.message.contains("refused before its command")
    ));
    assert!(outcome(&canwu, "office.granary.0").is_none());
    for action in ["office.treasury.0", "office.mint.0", "office.salt.0"] {
        assert_eq!(
            outcome(&canwu, action).map(|settled| settled.disposition),
            Some(FiscalActionDisposition::Applied),
            "{action}"
        );
    }
    assert_same_books(&canwu, &rounds);
    fixture.assert_restore_and_replay(&canwu);
}

#[test]
fn a_misaligned_chain_applies_nothing() {
    let fixture = Fixture::new();
    let mut canwu = fixture.runtime(four_offices());
    let commands = day_commands(&canwu);
    open_tickets(&mut canwu, &commands);
    let before = ledger_digests(&canwu);
    queue_chain(&mut canwu, &commands);
    queue_unrelated_step(&mut canwu);
    assert_eq!(round(&mut canwu).len(), 2);

    for (ticket, outcome) in (1_u64..).zip(decision_outcomes(&canwu, 0)) {
        assert!(
            matches!(
                &outcome,
                Some(DecisionAttemptOutcome::Rejected {
                    code: DecisionAttemptErrorCode::SimulationRevisionConflict,
                    message,
                }) if message.contains(DECISION_REVISION_MISALIGNED)
            ),
            "decision {ticket}: {outcome:?}"
        );
    }
    for office in offices() {
        let action = format!("{}.0", office.controller);
        assert!(outcome(&canwu, &action).is_none(), "{action}");
    }
    let after = ledger_digests(&canwu);
    for office in offices() {
        assert_eq!(
            after[&office.scope], before[&office.scope],
            "{}",
            office.scope
        );
    }
    fixture.assert_restore_and_replay(&canwu);
}

#[test]
fn a_misaligned_chain_names_its_cause_and_a_resend_settles() {
    let fixture = Fixture::new();
    let mut canwu = fixture.runtime(four_offices());
    let commands = day_commands(&canwu);
    open_tickets(&mut canwu, &commands);
    let start = canwu.revision();
    queue_chain(&mut canwu, &commands);
    queue_unrelated_step(&mut canwu);
    assert_eq!(round(&mut canwu).len(), 2);

    // The step the chain did not count took the first decision's revision;
    // each later decision's revision was taken by the refused command of
    // the decision before it.
    let mut taken_by = attempt_of(&canwu, start + 1);
    for (ticket, outcome) in (1_u64..).zip(decision_outcomes(&canwu, 0)) {
        let expected = start + ticket - 1;
        let Some(DecisionAttemptOutcome::Rejected {
            code: DecisionAttemptErrorCode::SimulationRevisionConflict,
            message,
        }) = &outcome
        else {
            panic!("decision {ticket}: {outcome:?}");
        };
        assert!(
            message.ends_with(&format!(
                "{DECISION_REVISION_MISALIGNED}: revision {expected} was taken by command attempt {taken_by}"
            )),
            "decision {ticket}: {message}"
        );
        taken_by = attempt_of(&canwu, 1_000_000 + ticket);
    }

    // Resent next boundary, with fresh decision and command request IDs and
    // each resolution naming its new command request, the chain settles.
    let resend = Send {
        version: 1,
        send: 1,
    };
    queue_chain_as(&mut canwu, &commands, [resend; 4]);
    assert_eq!(round(&mut canwu).len(), 2);
    for (ticket, outcome) in (1_u64..).zip(decision_outcomes(&canwu, 1)) {
        assert!(
            matches!(&outcome, Some(DecisionAttemptOutcome::Accepted { .. })),
            "resent decision {ticket}: {outcome:?}"
        );
    }
    for office in offices() {
        let action = format!("{}.0", office.controller);
        assert_eq!(
            outcome(&canwu, &action).map(|settled| settled.disposition),
            Some(FiscalActionDisposition::Applied),
            "{action}"
        );
    }
    fixture.assert_restore_and_replay(&canwu);
}

#[test]
fn a_refused_issuer_is_recorded_and_the_others_settle() {
    let fixture = Fixture::new();
    // The granary's controller files under the treasury's binding, which its
    // decision cannot speak for; the mint decides against its ledger's
    // revision before an earlier assessment settles there.
    let commands = |canwu: &mut Canwu| {
        let [treasury_command, _, mint_command, salt_command] = day_commands(&*canwu);
        let overreach: FiscalActionBatch = assessment(
            "office.granary.0",
            TREASURY_AUTHORITY,
            &treasury_scope(1),
            CYCLE,
        )
        .current(&*canwu);
        let earlier =
            assessment("mint.earlier", MINT_AUTHORITY, MINT_SCOPE, CYCLE).current(&*canwu);
        enqueue_requests(canwu, &[(DEPUTY, earlier)]);
        round(canwu);
        [
            treasury_command,
            fiscal_action_command(&overreach).expect("batch command"),
            mint_command,
            salt_command,
        ]
    };

    let mut rounds = fixture.runtime(four_offices());
    let day = commands(&mut rounds);
    open_tickets(&mut rounds, &day);
    decide_in_rounds(&mut rounds, &day);

    let mut canwu = fixture.runtime(four_offices());
    let day = commands(&mut canwu);
    open_tickets(&mut canwu, &day);
    queue_chain(&mut canwu, &day);
    assert_eq!(round(&mut canwu).len(), 2);

    // Every decision is admitted; the granary's command is refused at
    // admission as a recorded attempt, and its revision keeps the chain.
    for ticket in 1_u64..=4 {
        assert!(
            matches!(
                canwu
                    .decision_attempt(DecisionRequestId::new(ticket * 10 + 1))
                    .map(|attempt| &attempt.outcome),
                Some(DecisionAttemptOutcome::Accepted { .. })
            ),
            "decision {ticket}"
        );
    }
    let refusal = admission_rejection(&canwu, "office.granary.0").expect("a recorded refusal");
    assert_eq!(refusal.code, ErrorCode::InvalidAuthority);
    assert!(
        canwu.command_attempts().iter().any(|attempt| {
            attempt.request_id == Some(CommandRequestId::new(1_000_002))
                && matches!(attempt.outcome, CommandAttemptOutcome::Rejected { .. })
        }),
        "the granary's command attempt is recorded as rejected"
    );
    assert!(outcome(&canwu, "office.granary.0").is_none());
    // The mint's entry is stale at settlement; the others are applied.
    assert_eq!(
        outcome(&canwu, "office.mint.0").map(|settled| settled.disposition),
        Some(FiscalActionDisposition::Rejected)
    );
    for action in ["office.treasury.0", "office.salt.0"] {
        assert_eq!(
            outcome(&canwu, action).map(|settled| settled.disposition),
            Some(FiscalActionDisposition::Applied),
            "{action}"
        );
    }
    assert_same_books(&canwu, &rounds);
    fixture.assert_restore_and_replay(&canwu);
}
