use super::state::ingress_command_request;
use super::{
    BoundaryId, CanwuError, CauseRef, Command, CommandAuthority, CommandEnvelope, CommandIngress,
    CommandOutcome, CommandRequest, CommandRequestId, ControllerDecision, DecisionAction,
    DecisionAttemptErrorCode, DecisionAttemptOutcome, DecisionAttemptRecord, DecisionAuthority,
    DecisionController, DecisionError, DecisionMutation, DecisionPolicy, DecisionPolicyKind,
    DecisionRequestId, DecisionTicket, DecisionTicketId, DecisionTrace, DecisionTraceId, EntityRef,
    ErrorCode, IngressClass, IngressPayload, IngressReceipt, Issuer, MaintenanceChangeRecord,
    MaintenanceDisposition, MaintenanceIngressRequest, MaintenanceRejectionReceipt, SimTime,
    Simulation, VerifiedDecisionArchiveCommit, canonical_hash, claim_counter,
    invalid_snapshot_error, runtime_entity_identity_exists,
};
use serde::{Deserialize, Serialize};

pub const DECISION_REQUEST_COMMITMENT_DOMAIN: &str = "canwu.decision.ingress-request.v1";

/// Marks a decision attempt rejected as `SimulationRevisionConflict` because
/// its expected revision was taken, or not reached, by the steps of the very
/// boundary that admitted it: a chain of decisions queued for one instant
/// that a step the host did not count has shifted (see
/// [`Simulation::enqueue_decision`]). The message reads `decision request
/// <id> expected revision <e>, current revision is <c>; misaligned in this
/// boundary: ` and then either `revision <e> was taken by command attempt
/// <attempt>` or `<k> steps came before it, not <j>`. A decision whose
/// revision an earlier boundary passed keeps the plain message.
pub const DECISION_REVISION_MISALIGNED: &str = "misaligned in this boundary";

/// The error a refused decision's nested command is recorded with when the
/// command's own ingress checks pass: the decision's refusal, as an expected
/// command rejection: `IssuerUnavailable` for an unavailable issuer or
/// decision maker, and `InvalidAuthority` otherwise, since the command has no
/// validated decision. A decision refused for its revision never reaches
/// this mapping: enqueue gives its nested command the decision's revision,
/// so the command's own revision check refuses it first.
pub(super) fn decision_command_refusal(
    request_id: DecisionRequestId,
    code: DecisionAttemptErrorCode,
    message: &str,
) -> CanwuError {
    let error_code = match code {
        DecisionAttemptErrorCode::IssuerUnavailable
        | DecisionAttemptErrorCode::DecisionMakerUnavailable => ErrorCode::IssuerUnavailable,
        _ => ErrorCode::InvalidAuthority,
    };
    CanwuError::new(
        error_code,
        format!("decision request {request_id} was refused before its command: {message}"),
    )
}

/// The revision and the next command attempt ID a boundary starts its
/// admission at: what names the cause of a decision misaligned in it.
#[derive(Clone, Copy, Debug)]
pub(super) struct AdmissionStart {
    pub(super) revision: u64,
    pub(super) first_attempt: u64,
}

/// The message of a decision attempt rejected for its revision: the plain
/// conflict, or, when the mismatch arose in the admitting boundary, the
/// misalignment and its cause. `cause` is the command attempt that took the
/// expected revision when it lies in this boundary below the current one.
pub(super) fn decision_revision_message(
    request_id: DecisionRequestId,
    expected: u64,
    current: u64,
    boundary_start: u64,
    cause: Option<u64>,
) -> String {
    let plain = format!(
        "decision request {request_id} expected revision {expected}, current revision is {current}"
    );
    if expected < boundary_start || expected == current {
        return plain;
    }
    let detail = match cause {
        Some(attempt) if expected < current => {
            format!("revision {expected} was taken by command attempt {attempt}")
        }
        _ => format!(
            "{} steps came before it, not {}",
            current - boundary_start,
            expected - boundary_start
        ),
    };
    format!("{plain}; {DECISION_REVISION_MISALIGNED}: {detail}")
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DecisionIngressRequest {
    pub request_id: DecisionRequestId,
    pub expected_revision: u64,
    pub mutation: DecisionMutation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Box<CommandRequest>>,
}

impl DecisionIngressRequest {
    #[must_use]
    pub const fn new(
        request_id: DecisionRequestId,
        expected_revision: u64,
        mutation: DecisionMutation,
    ) -> Self {
        Self {
            request_id,
            expected_revision,
            mutation,
            command: None,
        }
    }

    #[must_use]
    pub fn with_command(mut self, command: CommandRequest) -> Self {
        self.command = Some(Box::new(command));
        self
    }

    /// Returns whether this request resolves a ticket with random draw
    /// evidence. Only a boundary `ResolveDecisionRandomly` directive may
    /// generate such a request; host-authored ingress cannot carry a draw.
    #[must_use]
    pub fn carries_random_evidence(&self) -> bool {
        matches!(
            &self.mutation,
            DecisionMutation::Resolve { decision, .. } if decision.random.is_some()
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DecisionEvaluation {
    Pending(super::PolicyDecision),
    Prepared(PreparedDecisionIngress),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreparedDecisionIngress {
    pub request: DecisionIngressRequest,
    pub selected_action: Option<DecisionAction>,
}

impl Simulation {
    #[must_use]
    pub fn decision_ticket(&self, id: DecisionTicketId) -> Option<&DecisionTicket> {
        self.state.current.decisions.ticket(id)
    }

    #[must_use]
    pub fn decision_controller(&self, id: &str) -> Option<&super::DecisionControllerBinding> {
        self.state.current.decisions.controller(id)
    }

    #[must_use]
    pub fn decision_trace(&self, id: DecisionTraceId) -> Option<&DecisionTrace> {
        self.state.current.decisions.trace(id)
    }

    #[must_use]
    pub fn decision_attempt(&self, id: DecisionRequestId) -> Option<&DecisionAttemptRecord> {
        self.state.current.decisions.attempt(id)
    }

    #[must_use]
    pub fn decision_hot_state(&self) -> super::DecisionHotState {
        self.state.current.decisions.decision_hot_state()
    }

    /// The tickets the latest settled boundary's admitted `Open`s created, in
    /// admission order, at their current version. Empty before the first
    /// boundary and after a boundary that opened none. Persisted with the
    /// decision state, so a restored, sealed, or replayed run answers alike.
    /// Trusted-host read of ground truth.
    pub fn decision_tickets_opened(&self) -> impl Iterator<Item = &DecisionTicket> {
        self.state.current.decisions.tickets_opened_in_batch()
    }

    /// The open tickets whose decision maker is `decision_maker`, in
    /// ticket-ID order, from an index of the open tickets. Trusted-host read
    /// of ground truth.
    pub fn open_decision_tickets_of<'a>(
        &'a self,
        decision_maker: &EntityRef,
    ) -> impl Iterator<Item = &'a DecisionTicket> + use<'a> {
        self.state
            .current
            .decisions
            .open_tickets_of_decision_maker(decision_maker)
    }

    /// The open tickets assigned to the controller `controller_id`, in
    /// ticket-ID order, from an index of the open tickets. Trusted-host read
    /// of ground truth.
    pub fn open_decision_tickets_of_controller<'a>(
        &'a self,
        controller_id: &str,
    ) -> impl Iterator<Item = &'a DecisionTicket> + use<'a> {
        self.state
            .current
            .decisions
            .open_tickets_of_controller(controller_id)
    }

    #[must_use]
    pub fn decision_history_location(
        &self,
        key: &super::DecisionHistoryKey,
    ) -> super::DecisionHistoryLocation {
        self.state.current.decisions.decision_locator(key)
    }

    pub fn decision_history_location_with_provider(
        &self,
        key: &super::DecisionHistoryKey,
        provider: &dyn super::DecisionArchiveProvider,
    ) -> Result<super::DecisionHistoryLocation, CanwuError> {
        self.state
            .current
            .decisions
            .decision_locator_with_provider(key, provider)
            .map_err(decision_error)
    }

    /// Prepares an archive of terminal decision history (closed tickets,
    /// attempts, and traces whose ticket is terminal or archived) without
    /// changing the run. The host stores every returned blob before it
    /// commits. An open ticket, a trace of an open ticket, a key that is not
    /// resident, a key already archived, a duplicate key, or a batch that is
    /// empty or larger than [`super::MAX_DECISION_ARCHIVE_BATCH_ENTRIES`] is
    /// refused.
    pub fn prepare_decision_archive(
        &self,
        keys: &[super::DecisionHistoryKey],
    ) -> Result<super::PreparedDecisionArchive, CanwuError> {
        self.state
            .current
            .decisions
            .prepare_decision_archive(keys)
            .map_err(decision_error)
    }

    /// Verifies a prepared archive against the blobs `provider` reads back
    /// and queues its compact receipt transition as maintenance ingress due
    /// now. The hot records leave the run only when the next boundary admits
    /// that ingress; the boundary records the disposition in its maintenance
    /// changes, `RejectedStale` when the decision history changed after the
    /// commit was queued (a change before the call fails the call with
    /// `InvalidDecision`), or another archive commit applied before it in the same
    /// boundary: one archive commit applies per boundary. Repeating a commit
    /// that is still queued returns its receipt; a decided one does not
    /// block a new commit with the same token.
    pub fn commit_decision_archive(
        &mut self,
        prepared: &super::PreparedDecisionArchive,
        provider: &dyn super::DecisionArchiveProvider,
    ) -> Result<IngressReceipt, CanwuError> {
        let verified = self
            .state
            .current
            .decisions
            .verify_decision_archive(prepared, provider)
            .map_err(decision_error)?;
        let at = self.time();
        self.enqueue_decision_archive_commit(at, 0, verified)
    }

    /// One decision-history record: the resident record while it is hot,
    /// else the archived blob `provider` returns, checked against the
    /// committed receipt. `None` when the run never held the key and its
    /// locator bucket is resident or holds nothing archived. A blob that is
    /// missing or disagrees with its receipt, or a cold locator bucket (after
    /// a paged-checkpoint restore) the provider cannot serve, is an error,
    /// never `None`.
    pub fn load_decision_history(
        &self,
        key: &super::DecisionHistoryKey,
        provider: &dyn super::DecisionArchiveProvider,
    ) -> Result<Option<super::DecisionArchiveRecord>, CanwuError> {
        self.state
            .current
            .decisions
            .load_decision_history(key, provider)
            .map_err(decision_error)
    }

    pub fn prepare_decision(
        &self,
        decision_request_id: DecisionRequestId,
        command_request_id: Option<CommandRequestId>,
        ticket_id: DecisionTicketId,
        policy: &dyn DecisionPolicy,
    ) -> Result<DecisionEvaluation, CanwuError> {
        self.prepare_decision_at(
            self.state.scheduler.now,
            decision_request_id,
            command_request_id,
            ticket_id,
            policy,
        )
    }

    pub fn prepare_decision_at(
        &self,
        due_at: SimTime,
        decision_request_id: DecisionRequestId,
        command_request_id: Option<CommandRequestId>,
        ticket_id: DecisionTicketId,
        policy: &dyn DecisionPolicy,
    ) -> Result<DecisionEvaluation, CanwuError> {
        self.ensure_runtime_ready()?;
        if due_at < self.state.scheduler.now {
            return Err(CanwuError::new(
                ErrorCode::SimulationTimeConflict,
                "a decision cannot be prepared behind committed simulation time",
            ));
        }
        let ticket = self.decision_ticket(ticket_id).ok_or_else(|| {
            CanwuError::new(
                ErrorCode::InvalidDecision,
                format!("decision ticket {ticket_id} was not found"),
            )
        })?;
        if ticket.deadline.is_some_and(|deadline| deadline < due_at) {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                format!("decision ticket {ticket_id} has expired"),
            ));
        }
        let controller = self
            .state
            .current
            .decisions
            .controller(&ticket.assigned_controller)
            .ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidDecision,
                    "decision ticket names an unknown controller",
                )
            })?;
        super::persons::validate_decision_preparation(
            &self.state.current.person_availability,
            ticket,
            controller,
        )?;
        match DecisionController::evaluate(ticket, controller, policy).map_err(decision_error)? {
            ControllerDecision::Pending(decision) => Ok(DecisionEvaluation::Pending(decision)),
            ControllerDecision::Authoritative { decision, action } => {
                let command = match &action {
                    Some(DecisionAction::Command { command }) => {
                        let request_id = command_request_id.ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::InvalidDecision,
                                "a selected command option requires a command request ID",
                            )
                        })?;
                        let command: Command =
                            serde_json::from_value(command.clone()).map_err(|error| {
                                CanwuError::new(
                                    ErrorCode::InvalidDecision,
                                    format!("decision option contains an invalid command: {error}"),
                                )
                            })?;
                        Some(CommandRequest::new(
                            request_id,
                            self.revision(),
                            CommandEnvelope::new(controller_issuer(controller), command)
                                .with_authority(controller_authority(controller))
                                .at_time(due_at),
                        ))
                    }
                    Some(DecisionAction::None) | None => {
                        if command_request_id.is_some() {
                            return Err(CanwuError::new(
                                ErrorCode::InvalidDecision,
                                "a non-command option cannot reserve a command request ID",
                            ));
                        }
                        None
                    }
                };
                let mutation = DecisionMutation::Resolve {
                    ticket_id,
                    expected_version: ticket.version,
                    controller_id: controller.id.clone(),
                    policy: controller.policy.clone(),
                    decision,
                    command_request_id,
                };
                let request = DecisionIngressRequest {
                    request_id: decision_request_id,
                    expected_revision: self.revision(),
                    mutation,
                    command: command.map(Box::new),
                };
                Ok(DecisionEvaluation::Prepared(PreparedDecisionIngress {
                    request,
                    selected_action: action,
                }))
            }
        }
    }

    /// Queues one decision request for the boundary at `due_at`.
    ///
    /// The request's `expected_revision` (and its nested command's, which
    /// must equal it) is the current revision; for a decision due now
    /// (`due_at` is the current time) it may also be any revision ahead of
    /// it. Anything else is refused with `SimulationRevisionConflict` and
    /// queues nothing. Admission requires the exact revision: a decision
    /// whose revision is not the run's when the boundary reaches it is
    /// recorded as a rejected attempt (`SimulationRevisionConflict`), never a
    /// failed boundary; when the mismatch arose in that boundary, its
    /// message carries [`DECISION_REVISION_MISALIGNED`] and names the cause.
    ///
    /// Counting (G-121): the boundary at the current instant starts at the
    /// current revision, and every command attempt it records advances the
    /// revision by one. Every tracked command due at that instant is admitted
    /// before every decision, whenever it was queued; decisions go by
    /// priority (higher first), then queue order, and boundary-generated
    /// decisions due then count like host ones. Every decision that carries
    /// a nested command takes exactly one revision, accepted or refused (a
    /// refused one records its command as a rejected attempt). So a host
    /// that queues N decisions with nested commands for now, at one priority,
    /// after counting the `m` tracked commands due now, names revisions
    /// `R + m` to `R + m + N - 1`, and one boundary admits all of them. A
    /// step it did not count shifts the whole chain: each of its decisions is
    /// then refused, and none of their commands runs. Every completed boundary also advances the
    /// revision by one. To resend a refused decision, use a new decision
    /// request ID and a new nested command request ID, and name the new one
    /// in the resolution's `command_request_id`.
    pub fn enqueue_decision(
        &mut self,
        due_at: SimTime,
        priority: i32,
        request: DecisionIngressRequest,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_canonical_ingress_can_start()?;
        if self
            .state
            .metadata
            .run_configuration
            .declared()
            .is_some_and(|configuration| {
                configuration.interaction == super::InteractionPolicy::ReadOnly
            })
        {
            return Err(CanwuError::new(
                ErrorCode::InteractionReadOnly,
                "the run interaction policy rejects newly authored decision ingress",
            ));
        }
        if request.request_id.get() == 0 {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                "decision request IDs must be nonzero",
            ));
        }
        if request.carries_random_evidence() {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                "random draw evidence can only be generated by a boundary random decision resolution",
            ));
        }
        let input_hash = canonical_hash(
            "canwu.ingress.decision-request.v1",
            &(due_at, priority, &request),
        )?;
        if let Some(existing) = self
            .state
            .evidence
            .archived_decision_requests
            .get(&request.request_id)
        {
            if existing.input_hash == input_hash {
                return Ok(existing.receipt.clone());
            }
            return Err(CanwuError::new(
                ErrorCode::IdempotencyConflict,
                format!(
                    "decision request {} is already queued with different content",
                    request.request_id
                ),
            ));
        }
        for record in self.state.evidence.ingress_records() {
            let IngressPayload::Decision { request: existing } = &record.payload else {
                continue;
            };
            if existing.request_id != request.request_id {
                continue;
            }
            if existing.as_ref() == &request
                && record.due_at == due_at
                && record.priority == priority
            {
                return Ok(IngressReceipt {
                    ingress_id: record.id,
                    issued_at: record.issued_at,
                    due_at: record.due_at,
                });
            }
            return Err(CanwuError::new(
                ErrorCode::IdempotencyConflict,
                format!(
                    "decision request {} is already queued with different content",
                    request.request_id
                ),
            ));
        }
        // A decision due now may name a revision ahead of the current one, so
        // that the decisions with nested commands due at one instant name
        // consecutive revisions and one boundary admits them all (G-121).
        // Admission alone decides: it requires the exact revision and records
        // anything else as a rejected attempt. A revision behind can never
        // match, and one ahead for a later instant could be met by boundaries
        // the host did not decide on, so both are refused here.
        let ahead_now =
            request.expected_revision > self.revision() && due_at == self.state.scheduler.now;
        if request.expected_revision != self.revision() && !ahead_now {
            return Err(CanwuError::new(
                ErrorCode::SimulationRevisionConflict,
                format!(
                    "decision request {} expected revision {}, current revision is {}{}",
                    request.request_id,
                    request.expected_revision,
                    self.revision(),
                    if request.expected_revision > self.revision() {
                        "; a revision ahead is queued only for a decision due now"
                    } else {
                        ""
                    }
                ),
            ));
        }
        if let Some(command) = &request.command {
            if command.request_id.get() == 0 {
                return Err(CanwuError::new(
                    ErrorCode::InvalidDecision,
                    "nested decision command request IDs must be nonzero",
                ));
            }
            if command.expected_revision != request.expected_revision
                || command.envelope.expected_time != Some(due_at)
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidDecision,
                    "nested decision command must use the decision request revision and due-time guards",
                ));
            }
            if self.command_request_retired(command.request_id) {
                return Err(super::ingress::retired_request_error(command.request_id));
            }
            if self.command_request_id_is_in_use(command.request_id) {
                return Err(CanwuError::new(
                    ErrorCode::IdempotencyConflict,
                    format!(
                        "nested decision command request {} is already reserved or processed",
                        command.request_id
                    ),
                ));
            }
        }
        self.append_ingress(
            due_at,
            IngressClass::Decision,
            priority,
            IngressPayload::Decision {
                request: Box::new(request),
            },
            None,
            false,
        )
    }

    pub(super) fn append_boundary_decision_ingress(
        &mut self,
        boundary_id: BoundaryId,
        due_at: SimTime,
        priority: i32,
        request: DecisionIngressRequest,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_canonical_ingress_can_start()?;
        let expected_revision = self.revision().checked_add(1).ok_or_else(|| {
            CanwuError::new(
                ErrorCode::IdentifierExhausted,
                "boundary-generated decision revision is exhausted",
            )
        })?;
        if request.request_id.get() == 0 || request.expected_revision != expected_revision {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                "boundary-generated decision requires a nonzero ID and the post-boundary revision",
            ));
        }
        if self.decision_attempt(request.request_id).is_some()
            || self
                .state
                .evidence
                .archived_decision_requests
                .contains_key(&request.request_id)
            || self.state.evidence.ingress_records().any(|record| {
                matches!(
                    &record.payload,
                    IngressPayload::Decision { request: existing }
                        if existing.request_id == request.request_id
                )
            })
        {
            return Err(CanwuError::new(
                ErrorCode::IdempotencyConflict,
                format!(
                    "boundary-generated decision request {} is already reserved or processed",
                    request.request_id
                ),
            ));
        }
        if let Some(command) = &request.command
            && (command.request_id.get() == 0
                || command.expected_revision != request.expected_revision
                || command.envelope.expected_time != Some(due_at)
                || self.command_request_id_is_in_use(command.request_id))
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                "boundary-generated decision command identity or guards are invalid",
            ));
        }
        self.append_boundary_ingress(
            due_at,
            IngressClass::Decision,
            priority,
            IngressPayload::Decision {
                request: Box::new(request),
            },
            Some(CauseRef::Boundary(boundary_id)),
        )
    }

    pub(super) fn enqueue_decision_archive_commit(
        &mut self,
        due_at: SimTime,
        priority: i32,
        commit: VerifiedDecisionArchiveCommit,
    ) -> Result<IngressReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        self.ensure_canonical_ingress_can_start()?;
        self.state
            .current
            .decisions
            .commit_verified_decision_archive(&commit)
            .map_err(decision_error)?;
        // Only a commit still queued is "already queued": an admitted one
        // (applied or rejected stale) never blocks a new commit whose
        // preparation repeats its token. Every handle answers alike, whether
        // it keeps its settled ingress, sealed it, or released it, and the
        // scan is bounded by the queue rather than by the run's history.
        for record in self.pending_ingress() {
            let IngressPayload::Maintenance { request } = &record.payload else {
                continue;
            };
            let MaintenanceIngressRequest::DecisionArchive { commit: existing } = request.as_ref()
            else {
                continue;
            };
            if existing.token() == commit.token() {
                if existing == &commit && record.due_at == due_at && record.priority == priority {
                    return Ok(IngressReceipt {
                        ingress_id: record.id,
                        issued_at: record.issued_at,
                        due_at: record.due_at,
                    });
                }
                return Err(CanwuError::new(
                    ErrorCode::IdempotencyConflict,
                    "decision archive token is already queued with different content",
                ));
            }
        }
        self.append_ingress(
            due_at,
            IngressClass::ScheduledSystem,
            priority,
            IngressPayload::Maintenance {
                request: Box::new(MaintenanceIngressRequest::DecisionArchive { commit }),
            },
            Some(super::CauseRef::System(
                "canwu.core.decision-archive".to_owned(),
            )),
            false,
        )
    }

    pub(super) fn apply_maintenance_request(
        &mut self,
        request: MaintenanceIngressRequest,
    ) -> Result<
        (
            MaintenanceChangeRecord,
            super::maintenance::MaintenanceRecordChanges,
        ),
        CanwuError,
    > {
        match request {
            MaintenanceIngressRequest::DecisionArchive { commit } => {
                let observed_source_root = self
                    .state
                    .current
                    .decisions
                    .hot_history_commitment()
                    .map_err(decision_error)?;
                if observed_source_root != commit.source_root() {
                    return Ok((
                        MaintenanceChangeRecord {
                            kind: "decision_archive".to_owned(),
                            token: commit.token().to_owned(),
                            disposition: MaintenanceDisposition::RejectedStale,
                            source_root: observed_source_root.clone(),
                            target_root: observed_source_root.clone(),
                            rejection: Some(MaintenanceRejectionReceipt {
                                token: commit.token().to_owned(),
                                expected_source_root: commit.source_root().to_owned(),
                                observed_source_root,
                                reason:
                                    "decision archive source root changed after durable admission"
                                        .to_owned(),
                            }),
                        },
                        super::maintenance::MaintenanceRecordChanges::default(),
                    ));
                }
                self.state.current.decisions = self
                    .state
                    .current
                    .decisions
                    .commit_verified_decision_archive(&commit)
                    .map_err(decision_error)?;
                self.invalidate_commitments(super::CommitmentDomains::DECISIONS);
                let target_root = self
                    .state
                    .current
                    .decisions
                    .hot_history_commitment()
                    .map_err(decision_error)?;
                Ok((
                    MaintenanceChangeRecord {
                        kind: "decision_archive".to_owned(),
                        token: commit.token().to_owned(),
                        disposition: MaintenanceDisposition::Applied,
                        source_root: observed_source_root,
                        target_root,
                        rejection: None,
                    },
                    super::maintenance::MaintenanceRecordChanges::default(),
                ))
            }
            MaintenanceIngressRequest::OwnerAuthorized { commit } => {
                super::maintenance::validate_verified_commit_authorization_structure(
                    &commit,
                    &self.plugins,
                )?;
                let observed_source_root = canonical_hash(
                    "canwu.owner-authorized.source-domain-root.v1",
                    self.state.current.domain_records.roots(),
                )?;
                if observed_source_root != commit.source_root() {
                    return Ok((
                        MaintenanceChangeRecord {
                            kind: "owner_authorized".to_owned(),
                            token: commit.token().to_owned(),
                            disposition: MaintenanceDisposition::RejectedStale,
                            source_root: observed_source_root.clone(),
                            target_root: observed_source_root.clone(),
                            rejection: Some(MaintenanceRejectionReceipt {
                                token: commit.token().to_owned(),
                                expected_source_root: commit.source_root().to_owned(),
                                observed_source_root,
                                reason:
                                    "owner-authorized source root changed after durable admission"
                                        .to_owned(),
                            }),
                        },
                        super::maintenance::MaintenanceRecordChanges::default(),
                    ));
                }
                let record_changes = self.apply_owner_authorized_maintenance(&commit)?;
                let target_root = canonical_hash(
                    "canwu.owner-authorized.source-domain-root.v1",
                    self.state.current.domain_records.roots(),
                )?;
                Ok((
                    MaintenanceChangeRecord {
                        kind: "owner_authorized".to_owned(),
                        token: commit.token().to_owned(),
                        disposition: MaintenanceDisposition::Applied,
                        source_root: observed_source_root,
                        target_root,
                        rejection: None,
                    },
                    record_changes,
                ))
            }
        }
    }

    pub fn drive_decision(
        &mut self,
        due_at: SimTime,
        priority: i32,
        decision_request_id: DecisionRequestId,
        command_request_id: Option<CommandRequestId>,
        ticket_id: DecisionTicketId,
        policy: &dyn DecisionPolicy,
    ) -> Result<DecisionEvaluation, CanwuError> {
        let evaluation = self.prepare_decision_at(
            due_at,
            decision_request_id,
            command_request_id,
            ticket_id,
            policy,
        )?;
        if let DecisionEvaluation::Prepared(prepared) = &evaluation {
            self.enqueue_decision(due_at, priority, prepared.request.clone())?;
        }
        Ok(evaluation)
    }

    /// Admits one decision request in a boundary whose admission began at
    /// `start`. A refused request that carries a nested command still takes
    /// one revision: its command is recorded as a rejected attempt
    /// ([`Self::refuse_decision_command`]). The exception for a nested
    /// request ID already in use cannot arise: enqueue and boundary
    /// generation refuse such an ID.
    pub(super) fn apply_decision_request(
        &mut self,
        request: DecisionIngressRequest,
        start: AdmissionStart,
    ) -> Result<Option<CommandOutcome>, CanwuError> {
        let request_commitment = canonical_hash(DECISION_REQUEST_COMMITMENT_DOMAIN, &request)?;
        let decision_request_id = request.request_id;
        let decision_expected_revision = request.expected_revision;
        let revision_before = self.revision();
        if request.expected_revision != self.revision() {
            let cause = (start.revision..revision_before)
                .contains(&request.expected_revision)
                .then(|| start.first_attempt + (request.expected_revision - start.revision));
            return self.record_decision_rejection(
                request.request_id,
                request.expected_revision,
                request_commitment.clone(),
                DecisionAttemptErrorCode::SimulationRevisionConflict,
                decision_revision_message(
                    request.request_id,
                    request.expected_revision,
                    revision_before,
                    start.revision,
                    cause,
                ),
                request.command.as_deref(),
            );
        }
        if let Some(command) = &request.command
            && !self.command_request_id_is_unique_for_admitted_decision(command.request_id)
        {
            return self.record_decision_rejection(
                request.request_id,
                request.expected_revision,
                request_commitment.clone(),
                DecisionAttemptErrorCode::CommandRequestConflict,
                format!(
                    "nested decision command request {} is not unique at admission",
                    command.request_id
                ),
                None,
            );
        }
        if let Err(error) = self.validate_decision_mutation_entities(&request.mutation) {
            return self.record_decision_rejection(
                request.request_id,
                request.expected_revision,
                request_commitment.clone(),
                DecisionAttemptErrorCode::EntityUnavailable,
                error.message,
                request.command.as_deref(),
            );
        }
        if let Some((code, message)) = super::persons::decision_mutation_availability_error(
            &request.mutation,
            &self.state.current.decisions,
            &self.state.current.person_availability,
        ) {
            return self.record_decision_rejection(
                request.request_id,
                request.expected_revision,
                request_commitment.clone(),
                code,
                message,
                request.command.as_deref(),
            );
        }
        let trace_claim = if matches!(request.mutation, DecisionMutation::Resolve { .. }) {
            let (id, next_id) = claim_counter(
                self.state.counters.next_decision_trace_id,
                "decision trace ID",
            )?;
            Some((DecisionTraceId::new(id), next_id))
        } else {
            None
        };
        let mut decisions = self.state.current.decisions.clone();
        let prepared = match decisions.apply(
            request.mutation,
            self.state.scheduler.now,
            trace_claim.map(|(id, _)| id),
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                return self.record_decision_rejection(
                    request.request_id,
                    request.expected_revision,
                    request_commitment.clone(),
                    error.code.into(),
                    error.message,
                    request.command.as_deref(),
                );
            }
        };
        let controller = prepared
            .trace
            .as_ref()
            .and_then(|trace| decisions.controller(&trace.controller_id));
        let decision_controller_id = controller.map(|controller| controller.id.clone());
        match (&prepared.action, &request.command) {
            (Some(DecisionAction::Command { command }), Some(request)) => {
                let expected: Command = match serde_json::from_value(command.clone()) {
                    Ok(command) => command,
                    Err(error) => {
                        return self.record_decision_rejection(
                            decision_request_id,
                            decision_expected_revision,
                            request_commitment.clone(),
                            DecisionAttemptErrorCode::InvalidDecision,
                            format!("decision option contains an invalid command: {error}"),
                            Some(request),
                        );
                    }
                };
                if request.envelope.command != expected
                    || request.expected_revision != self.revision()
                    || prepared
                        .trace
                        .as_ref()
                        .and_then(|trace| trace.command_request_id)
                        != Some(request.request_id)
                {
                    return self.record_decision_rejection(
                        decision_request_id,
                        decision_expected_revision,
                        request_commitment.clone(),
                        DecisionAttemptErrorCode::InvalidDecision,
                        "nested command does not match the selected decision option".to_owned(),
                        Some(request),
                    );
                }
                let controller = controller.ok_or_else(|| {
                    invalid_snapshot_error("decision trace does not resolve its controller binding")
                })?;
                if request.envelope.issuer != controller_issuer(controller)
                    || request.envelope.authority.as_ref()
                        != Some(&controller_authority(controller))
                    || request.envelope.expected_time != Some(self.state.scheduler.now)
                {
                    return self.record_decision_rejection(
                        decision_request_id,
                        decision_expected_revision,
                        request_commitment.clone(),
                        DecisionAttemptErrorCode::InvalidDecision,
                        "nested command issuer, authority, or time guard was not derived from the decision controller".to_owned(),
                        Some(request),
                    );
                }
            }
            (Some(DecisionAction::None) | None, None) => {}
            _ => {
                return self.record_decision_rejection(
                    decision_request_id,
                    decision_expected_revision,
                    request_commitment.clone(),
                    DecisionAttemptErrorCode::InvalidDecision,
                    "decision action and nested command disagree".to_owned(),
                    request.command.as_deref(),
                );
            }
        }
        let trace_id = prepared.trace.as_ref().map(|trace| trace.id);
        let command_request_id = request.command.as_ref().map(|request| request.request_id);
        decisions
            .append_attempt(DecisionAttemptRecord {
                request_id: decision_request_id,
                request_commitment,
                at: self.state.scheduler.now,
                revision_before,
                expected_revision: decision_expected_revision,
                outcome: DecisionAttemptOutcome::Accepted {
                    trace_id,
                    command_request_id,
                },
            })
            .map_err(decision_error)?;
        if let Some((_, next_id)) = trace_claim {
            self.state.counters.next_decision_trace_id = next_id;
        }
        self.state.current.decisions = decisions;
        self.invalidate_commitments(super::CommitmentDomains::DECISIONS);
        let Some(command) = request.command else {
            return Ok(None);
        };
        let CommandRequest {
            request_id,
            expected_revision,
            envelope,
        } = *command;
        self.admit_command(
            Some(request_id),
            Some(expected_revision),
            envelope,
            CommandIngress::LiveRequest,
            decision_controller_id,
            true,
        )
        .map(Some)
    }

    /// Records a refused decision attempt and, when the request carries a
    /// nested command (`command`), records that command as a rejected
    /// attempt, so that the refused decision takes its revision.
    #[allow(clippy::too_many_arguments)]
    fn record_decision_rejection(
        &mut self,
        request_id: DecisionRequestId,
        expected_revision: u64,
        request_commitment: String,
        code: DecisionAttemptErrorCode,
        message: String,
        command: Option<&CommandRequest>,
    ) -> Result<Option<CommandOutcome>, CanwuError> {
        let refusal = command.map(|_| decision_command_refusal(request_id, code, &message));
        self.state
            .current
            .decisions
            .append_attempt(DecisionAttemptRecord {
                request_id,
                request_commitment,
                at: self.state.scheduler.now,
                revision_before: self.revision(),
                expected_revision,
                outcome: DecisionAttemptOutcome::Rejected { code, message },
            })
            .map_err(decision_error)?;
        self.invalidate_commitments(super::CommitmentDomains::DECISIONS);
        match (command, refusal) {
            (Some(command), Some(refusal))
                if self.command_request_id_is_unique_for_admitted_decision(command.request_id) =>
            {
                self.refuse_decision_command(command.clone(), refusal)
                    .map(Some)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn command_request_id_is_in_use(&self, request_id: CommandRequestId) -> bool {
        self.state
            .evidence
            .archived_command_requests
            .contains_key(&request_id)
            || self
                .state
                .evidence
                .archived_ingress_requests
                .contains_key(&request_id)
            || self
                .state
                .evidence
                .archived_decision_command_requests
                .contains(&request_id)
            || self
                .state
                .evidence
                .retired_command_requests
                .contains(request_id)
            || self.retained_attempt_exists(request_id)
            || self.retained_queued_request_count(request_id) > 0
    }

    /// Whether a retained attempt carries a command request, from the
    /// command-history index; a debug build checks it against the scan.
    fn retained_attempt_exists(&self, request_id: CommandRequestId) -> bool {
        let evidence = &self.state.evidence;
        let indexed = evidence.retained_attempt_for_request(request_id).is_some();
        debug_assert_eq!(
            indexed,
            evidence
                .command_attempts
                .iter()
                .any(|attempt| attempt.request_id == Some(request_id)),
            "the command-history index diverged from the retained attempts"
        );
        indexed
    }

    /// How many retained command and decision ingress records carry a
    /// command request, from the command-history index; a debug build checks
    /// it against the scan.
    fn retained_queued_request_count(&self, request_id: CommandRequestId) -> usize {
        let evidence = &self.state.evidence;
        let indexed = evidence.retained_queued_request_count(request_id);
        debug_assert_eq!(
            indexed,
            evidence
                .ingress
                .iter()
                .filter(|record| ingress_command_request(record) == Some(request_id))
                .count(),
            "the command-history index diverged from the retained ingress"
        );
        indexed
    }

    /// Whether the admitted decision is the only record that carries its
    /// nested command request. The decision is retained, or was archived by
    /// a seal while it was pending, so it is counted wherever it lies: in the
    /// retained ingress or in the archived decision command requests. No
    /// other decision can carry the same request, because queuing one that
    /// does is refused while the request is in use.
    fn command_request_id_is_unique_for_admitted_decision(
        &self,
        request_id: CommandRequestId,
    ) -> bool {
        let evidence = &self.state.evidence;
        let archived = usize::from(
            evidence
                .archived_decision_command_requests
                .contains(&request_id),
        );
        let retained = self.retained_queued_request_count(request_id);
        !evidence.archived_command_requests.contains_key(&request_id)
            && !evidence.archived_ingress_requests.contains_key(&request_id)
            && !evidence.retired_command_requests.contains(request_id)
            && !self.retained_attempt_exists(request_id)
            && archived + retained == 1
    }

    fn validate_decision_mutation_entities(
        &self,
        mutation: &DecisionMutation,
    ) -> Result<(), CanwuError> {
        let entity_exists =
            |entity: &EntityRef| runtime_entity_identity_exists(&self.state, entity);
        let validate_authority = |authority: &DecisionAuthority| {
            let valid = match authority {
                DecisionAuthority::Actor { actor } => entity_exists(&EntityRef::Person(*actor)),
                DecisionAuthority::Institution {
                    institution,
                    responsible_actor,
                } => {
                    entity_exists(institution)
                        && responsible_actor
                            .is_none_or(|actor| entity_exists(&EntityRef::Person(actor)))
                }
                DecisionAuthority::Council { .. }
                | DecisionAuthority::NoResponsibleActor { .. } => true,
            };
            valid.then_some(()).ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidDecision,
                    "decision controller authority references an unknown entity",
                )
            })
        };
        match mutation {
            DecisionMutation::RegisterController { controller } => {
                validate_authority(&controller.authority)?;
                if controller
                    .command_subject
                    .as_ref()
                    .is_some_and(|entity| !entity_exists(entity))
                {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidDecision,
                        "decision controller command subject references an unknown entity",
                    ));
                }
            }
            DecisionMutation::Open { ticket } if !entity_exists(&ticket.decision_maker) => {
                return Err(CanwuError::new(
                    ErrorCode::InvalidDecision,
                    "decision maker references an unknown entity",
                ));
            }
            DecisionMutation::Open { .. }
            | DecisionMutation::ReplaceOptions { .. }
            | DecisionMutation::ExtendDeadline { .. }
            | DecisionMutation::Reassign { .. }
            | DecisionMutation::Resolve { .. }
            | DecisionMutation::Cancel { .. } => {}
        }
        Ok(())
    }
}

pub(super) fn controller_issuer(controller: &super::DecisionControllerBinding) -> Issuer {
    match controller.policy.kind {
        DecisionPolicyKind::Human => Issuer::Human(controller.id.clone()),
        DecisionPolicyKind::Utility
        | DecisionPolicyKind::Rule
        | DecisionPolicyKind::Random
        | DecisionPolicyKind::External
        | DecisionPolicyKind::Llm => Issuer::Ai(controller.id.clone()),
    }
}

pub(super) fn controller_authority(
    controller: &super::DecisionControllerBinding,
) -> CommandAuthority {
    let decision_origin = match &controller.authority {
        DecisionAuthority::Actor { actor } => super::DecisionOrigin::Actor { actor: *actor },
        DecisionAuthority::Institution {
            institution,
            responsible_actor,
        } => super::DecisionOrigin::Institution {
            institution: institution.clone(),
            responsible_actor: *responsible_actor,
        },
        DecisionAuthority::Council { council_id } => super::DecisionOrigin::Council {
            council_id: council_id.clone(),
        },
        DecisionAuthority::NoResponsibleActor { reason } => {
            super::DecisionOrigin::NoResponsibleActor {
                reason: reason.clone(),
            }
        }
    };
    CommandAuthority {
        decision_origin,
        seat_id: controller.seat_id.clone(),
        permission_profile_id: controller.permission_profile_id.clone(),
        command_subject: controller.command_subject.clone(),
    }
}

#[allow(clippy::needless_pass_by_value)]
pub(super) fn decision_error(error: DecisionError) -> CanwuError {
    CanwuError::new(ErrorCode::InvalidDecision, error.to_string())
}
