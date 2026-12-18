use super::event_payloads::{KnowledgePublished, RuntimeEventPayload};
use super::ingress::{PluginIngressCancellationProof, valid_ingress_cancellation_reason};
use super::knowledge::{BodyShape, KnowledgeBudgetLedger, KnowledgeBudgetUsage, schema_retention};
use super::validation::{
    EvidenceAvailability, RuntimeValidationContext, resolve_evidence_reference,
};
use super::{
    AssertUnwindSafe, BTreeMap, BTreeSet, BoundaryChange, BoundaryContext, BoundaryDirective,
    BoundaryEmission, BoundaryEmissionKind, BoundaryId, BoundaryIngressGeneration,
    BoundaryKnowledgeChange, BoundaryPhase, BoundaryProposal, BoundaryReceipt, BoundaryRecord,
    BoundaryRequest, BoundaryStateHashFormat, BoundarySystemContract,
    BoundaryTransactionCheckpoint, CanwuError, CauseRef, Command, CommandEnvelope, CommandIngress,
    CommandRequest, CommitmentDomains, DecisionAction, DecisionIngressRequest, DecisionMutation,
    DecisionOutcome, DecisionPolicyKind, DecisionRandomEvidence, DecisionStage, DomainRecordChange,
    DomainRecordMutation, DomainRecordVersionSource, EntityRef, ErrorCode, EventKind, EvidenceRef,
    GENESIS_BOUNDARY_HASH, HashSet, IngressCancellationAuthority, IngressPayload,
    KnowledgeHolderRef, KnowledgeRecordId, PluginComponentKey, PluginComponentRecord,
    PluginRegistry, PolicyDecision, RandomDrawAddress, RandomDrawOutcome, RandomOperationTarget,
    RefCell, ReservationAllocation, ReservationDisposition, ReservationOffer,
    ReservationOfferRecord, ReservationPoolKey, ReservationRef, ReservationRequest,
    ReservationRequestRecord, RunConfigurationSnapshot, RuntimeCurrentState, RuntimeState,
    ScheduleKey, ScheduledAction, SimTime, Simulation, SimulationView, SimulationViewState,
    StateKey, StateVisibility, SystemCadence, SystemDirective, Value, canonical_hash,
    canonical_text, catch_unwind, claim_counter, component_key, compute_boundary_hash_with,
    invalid_snapshot_error, is_domain_record_state, proposal_entity_exists,
    proposal_entity_identity_exists, random, record_change_affected_entities, records,
    runtime_current_entity_exists, runtime_entity_exists,
    runtime_entity_exists_with_record_overlay, runtime_entity_identity_exists,
    validate_domain_dependents_with_records, validate_runtime_domain_dependents,
};
use super::{HolderPublication, KnowledgeSupersession};
use canwu_core::collections::PersistentOrdMap;
use canwu_knowledge::{
    HolderEntry, KnowledgeBodyDigest, KnowledgeRecordBody, KnowledgeRetention,
    StagedKnowledgeArrivals, StagedKnowledgeEntries,
};
use std::sync::Arc;

impl Simulation {
    pub fn settle_boundary(
        &mut self,
        request: BoundaryRequest,
    ) -> Result<BoundaryReceipt, CanwuError> {
        self.settle_boundary_with_state_hash_format(request, BoundaryStateHashFormat::CommitmentsV1)
    }

    pub(super) fn settle_boundary_with_state_hash_format(
        &mut self,
        request: BoundaryRequest,
        state_hash_format: BoundaryStateHashFormat,
    ) -> Result<BoundaryReceipt, CanwuError> {
        // Times the boundary when the host turned profiling on. The readings
        // stay in the profiler; settlement never branches on them, and a
        // boundary that fails leaves none.
        self.boundary_profiler.begin();
        let result = self.settle_boundary_transaction(request, state_hash_format);
        self.boundary_profiler.end(result.as_ref().ok());
        result
    }

    fn settle_boundary_transaction(
        &mut self,
        mut request: BoundaryRequest,
        state_hash_format: BoundaryStateHashFormat,
    ) -> Result<BoundaryReceipt, CanwuError> {
        self.ensure_runtime_ready()?;
        if request.at < self.state.scheduler.now {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "a settlement boundary cannot precede committed simulation time",
            ));
        }
        if self
            .state
            .scheduler
            .pending_ingress
            .get_min()
            .is_some_and(|key| key.due_at < request.at)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "a settlement boundary cannot step past earlier canonical ingress",
            ));
        }
        if request.cadences.contains(&SystemCadence::EventDriven) {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "event-driven cadence is derived from admitted events, not caller supplied",
            ));
        }
        request.cadences.sort();
        request.cadences.dedup();

        let transaction = BoundaryTransactionCheckpoint::capture(&self.state);
        match self.settle_boundary_inner(request, state_hash_format) {
            Ok(receipt) => Ok(receipt),
            Err(error) => {
                transaction.restore(&mut self.state);
                Err(error)
            }
        }
    }

    fn settle_boundary_inner(
        &mut self,
        mut request: BoundaryRequest,
        state_hash_format: BoundaryStateHashFormat,
    ) -> Result<BoundaryReceipt, CanwuError> {
        self.advance_to_before_boundary(request.at)?;

        // The tickets this boundary's admitted `Open`s create, and only
        // those, are the decision admission batch its systems and the host
        // read (`decision_tickets_opened`).
        if self.state.current.decisions.begin_admission_batch() {
            self.invalidate_commitments(CommitmentDomains::DECISIONS);
        }
        let admitted_ingress = self.take_due_ingress(request.at);
        for id in &admitted_ingress {
            self.state
                .evidence
                .pinned
                .set_ingress_status(*id, super::PluginIngressStatus::Admitted);
        }
        let admitted_ingress_index: HashSet<_> = admitted_ingress.iter().copied().collect();
        // A seat rebinding takes effect from the start of the boundary that
        // admits it, so every command this boundary admits meets the binding
        // it leaves in force.
        let seat_rebindings = self.apply_seat_rebindings(&admitted_ingress)?;
        let mut maintenance_changes = Vec::new();
        let mut maintenance_record_changes = Vec::new();
        let mut maintenance_released_markers = Vec::new();
        let mut calendar_marks = Vec::new();
        // Where this boundary's admission starts: a decision whose revision
        // its earlier steps took or did not reach names the cause.
        let admission_start = super::decision::AdmissionStart {
            revision: self.revision(),
            first_attempt: self.state.counters.next_command_attempt_id,
        };
        for ingress_id in &admitted_ingress {
            let record = self
                .state
                .evidence
                .ingress_record(*ingress_id)
                .cloned()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidSnapshot,
                        "pending ingress references an unknown record",
                    )
                })?;
            match record.payload {
                IngressPayload::Command { request: command } => {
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
                        None,
                        true,
                    )?;
                }
                IngressPayload::Calendar {
                    cadences,
                    calendar_marks: marks,
                } => {
                    request.cadences.extend(cadences);
                    calendar_marks.extend(marks);
                }
                IngressPayload::Plugin { .. } | IngressPayload::SeatRebinding { .. } => {}
                IngressPayload::PluginCancellation { .. } => {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidSnapshot,
                        "a terminal ingress cancellation cannot be admitted",
                    ));
                }
                IngressPayload::Decision { request } => {
                    self.apply_decision_request(*request, admission_start)?;
                }
                IngressPayload::Maintenance { request } => {
                    let (change, record_changes) = self.apply_maintenance_request(*request)?;
                    maintenance_changes.push(change);
                    maintenance_record_changes.extend(record_changes.changes);
                    maintenance_released_markers.extend(record_changes.released);
                }
            }
        }
        self.state
            .current
            .decisions
            .advance_time(request.at)
            .map_err(super::decision::decision_error)?;
        self.invalidate_commitments(CommitmentDomains::DECISIONS);
        self.execute_scheduled_at(request.at)?;
        request.cadences.sort();
        request.cadences.dedup();
        calendar_marks.sort();
        calendar_marks.dedup();

        let admitted_attempt_count = self
            .state
            .evidence
            .archived
            .command_attempt_count
            .checked_add(
                u64::try_from(self.state.evidence.command_attempts.len()).map_err(|_| {
                    invalid_snapshot_error("attempt journal exceeds admission cursor range")
                })?,
            )
            .ok_or_else(|| invalid_snapshot_error("attempt journal cursor is exhausted"))?;
        let admitted_command_count = self
            .state
            .evidence
            .archived
            .command_count
            .checked_add(
                u64::try_from(self.state.evidence.commands.len()).map_err(|_| {
                    invalid_snapshot_error("command journal exceeds admission cursor range")
                })?,
            )
            .ok_or_else(|| invalid_snapshot_error("command journal cursor is exhausted"))?;
        let admitted_event_count = self
            .state
            .evidence
            .archived
            .event_count
            .checked_add(
                u64::try_from(self.state.evidence.events.len()).map_err(|_| {
                    invalid_snapshot_error("event journal exceeds admission cursor range")
                })?,
            )
            .ok_or_else(|| invalid_snapshot_error("event journal cursor is exhausted"))?;
        let admitted_attempt_start = self
            .state
            .counters
            .admitted_attempt_count
            .checked_sub(self.state.evidence.archived.command_attempt_count)
            .ok_or_else(|| {
                invalid_snapshot_error("runtime attempt admission cursor precedes live evidence")
            })?;
        let admitted_attempt_start = usize::try_from(admitted_attempt_start).map_err(|_| {
            invalid_snapshot_error("runtime attempt admission cursor exceeds platform range")
        })?;
        let admitted_command_start = self
            .state
            .counters
            .admitted_command_count
            .checked_sub(self.state.evidence.archived.command_count)
            .ok_or_else(|| {
                invalid_snapshot_error("runtime command admission cursor precedes live evidence")
            })?;
        let admitted_command_start = usize::try_from(admitted_command_start).map_err(|_| {
            invalid_snapshot_error("runtime command admission cursor exceeds platform range")
        })?;
        let admitted_event_start = self
            .state
            .counters
            .admitted_event_count
            .checked_sub(self.state.evidence.archived.event_count)
            .ok_or_else(|| {
                invalid_snapshot_error("runtime event admission cursor precedes live evidence")
            })?;
        let admitted_event_start = usize::try_from(admitted_event_start).map_err(|_| {
            invalid_snapshot_error("runtime event admission cursor exceeds platform range")
        })?;
        let admitted_attempts: Vec<_> = self
            .state
            .evidence
            .command_attempts
            .get(admitted_attempt_start..)
            .ok_or_else(|| {
                invalid_snapshot_error("runtime attempt admission cursor exceeds its journal")
            })?
            .iter()
            .map(|record| record.id)
            .collect();
        let admitted_commands: Vec<_> = self
            .state
            .evidence
            .commands
            .get(admitted_command_start..)
            .ok_or_else(|| {
                invalid_snapshot_error("runtime command admission cursor exceeds its journal")
            })?
            .iter()
            .map(|record| record.id)
            .collect();
        let admitted_events: Vec<_> = self
            .state
            .evidence
            .events
            .get(admitted_event_start..)
            .ok_or_else(|| {
                invalid_snapshot_error("runtime event admission cursor exceeds its journal")
            })?
            .iter()
            .map(|event| event.id)
            .collect();

        let (boundary_id_value, next_boundary_id) =
            claim_counter(self.state.counters.next_boundary_id, "boundary ID")?;
        let (correlation_id, next_correlation_id) = claim_counter(
            self.state.counters.next_correlation_id,
            "boundary correlation ID",
        )?;
        self.state.counters.next_boundary_id = next_boundary_id;
        self.state.counters.next_correlation_id = next_correlation_id;
        let boundary_id = BoundaryId::new(boundary_id_value);
        let boundary_schedule_horizon = self.plugins.boundary_schedule_horizon();
        let current_boundary = super::boundary_window::summarize_boundary(
            &self.state.evidence,
            boundary_id,
            request.at,
            &request.cadences,
            &calendar_marks,
            &admitted_ingress,
        )?;

        // This copy shares its knowledge `Arc` with the live state, so an
        // arrival index a reader builds through it during phases 1 to 7 is
        // built in the live ledgers too, and commit and later boundaries
        // reuse it: the index is built at most once. Keep the share.
        let boundary_snapshot = self.state.current.clone();
        let boundary_time = self.state.scheduler.now;
        let systems = self.plugins.boundary_systems.clone();
        let state_owners = self.plugins.state_owners.clone();
        let record_schemas = self.plugins.record_schemas.clone();
        let mut allocations = BTreeMap::new();
        let mut allocation_records = Vec::new();
        let mut reservation_offer_records = Vec::new();
        let mut reservation_request_records = Vec::new();
        let mut offers = Vec::new();
        let mut requests = Vec::new();
        let mut random_overlay = boundary_snapshot.random_streams.clone();
        let mut pending_random_draws = Vec::new();
        // The working copy of the keyed-draw index for this boundary: it
        // shares structure with the committed index, first drops every draw
        // whose retirement time is at or before this boundary, gains the
        // draws of each system in turn, and replaces the committed index when
        // the draws commit. A boundary with nothing to retire keeps the tree.
        let mut keyed_random_draws = self.state.evidence.keyed_draws.clone();
        keyed_random_draws.retire_through(request.at);
        let mut visible_overlay = BTreeMap::new();
        let mut candidate_overlay = BTreeMap::new();
        let mut visible_record_overlay = BTreeMap::new();
        let mut candidate_record_overlay = BTreeMap::new();
        // The record stages phase 7 and phase 10 prepared for their commits.
        let mut prepared_ordinary_records = None;
        let mut prepared_transition_records = None;
        let mut visible_knowledge_overlay = StagedKnowledgeEntries::new();
        let mut visible_knowledge_arrivals = StagedKnowledgeArrivals::new();
        let mut pending_knowledge_changes = Vec::new();
        let mut pending_knowledge_digests = Vec::new();
        let mut knowledge_correlations = BTreeSet::new();
        // What the knowledge publications validated so far in this boundary
        // took from its budget, system by system in dispatch order, with the
        // reservations of the plugins whose publishers are due, and the next
        // local ID of each holder the boundary has published to.
        let mut knowledge_budget =
            KnowledgeBudgetLedger::new(self.plugins.knowledge_publication_reservations_due(
                &request.cadences,
                &calendar_marks,
                !admitted_events.is_empty() || !admitted_ingress.is_empty(),
            ));
        let mut knowledge_next_locals = BTreeMap::new();
        let mut ordinary = Vec::new();
        let mut transitions = Vec::new();
        let mut deferred = Vec::new();
        let mut evidence = PendingBoundaryEvidence::default();
        let mut person_writes = super::persons::BoundaryPersonWrites::default();
        let evaluation_limits = self.state.metadata.run_configuration.evaluation_limits();
        let mut evaluation_traces = Vec::new();
        let mut transition_ledger = super::transitions::BoundaryTransitionLedger::new(
            boundary_id,
            &self.state.scheduler.transition_manifests,
        );
        for change in maintenance_record_changes {
            let change_index = u64::try_from(evidence.record_changes.len()).map_err(|_| {
                CanwuError::new(
                    ErrorCode::IdentifierExhausted,
                    "boundary record-change index exceeds the persistent identifier space",
                )
            })?;
            index_current_domain_record_version(
                &mut self.state,
                boundary_id,
                change_index,
                &change,
            );
            let event = self.append_event(
                EventKind::plugin(change.plugin.clone(), change.operation.event_type()),
                record_change_affected_entities(&change),
                change.summary.clone(),
                Some(CauseRef::Boundary(boundary_id)),
                correlation_id,
            )?;
            evidence.emissions.push(BoundaryEmission {
                plugin: change.plugin.clone(),
                system: change.system.clone(),
                event: event.id,
                kind: BoundaryEmissionKind::RecordChange { change_index },
            });
            evidence
                .record_change_encodings
                .push(records::RecordChangeEncodings::of(&change)?);
            evidence.record_changes.push(change);
        }
        release_domain_record_markers(&mut self.state, &maintenance_released_markers);
        // One archive scope slot for the whole boundary, lent to every system
        // view of it and to the pin participants those views run.
        let archive_scope_slot = super::ArchiveScopeSlot::default();
        for phase in BoundaryPhase::ALL {
            // Profiled time between and around the systems of a phase is
            // staging; each system's dispatch, commits, and knowledge work
            // switch to their own engine phase and back.
            self.boundary_profiler
                .enter(super::BoundaryEnginePhase::Staging);
            match phase {
                BoundaryPhase::AtomicDomainCommit => {
                    let (same_boundary, next_boundary) =
                        partition_boundary_visibility(std::mem::take(&mut ordinary));
                    self.apply_boundary_stage(
                        boundary_id,
                        correlation_id,
                        same_boundary,
                        prepared_ordinary_records.take(),
                        &mut evidence,
                    )?;
                    deferred.extend(next_boundary);
                    visible_overlay.clear();
                    candidate_overlay.clear();
                    visible_record_overlay.clear();
                    candidate_record_overlay.clear();
                }
                BoundaryPhase::ConditionalTransitionCommit => {
                    // Audit ready transition manifests against the committed
                    // state phase 10 read, before the bundle commits.
                    transition_ledger.settle_ready(&self.state)?;
                    let (same_boundary, next_boundary) =
                        partition_boundary_visibility(std::mem::take(&mut transitions));
                    self.apply_boundary_stage(
                        boundary_id,
                        correlation_id,
                        same_boundary,
                        prepared_transition_records.take(),
                        &mut evidence,
                    )?;
                    deferred.extend(next_boundary);
                    if transition_ledger.requires_post_check() {
                        self.check_transition_post_versions(
                            &mut transition_ledger,
                            &record_schemas,
                            &deferred,
                        )?;
                    }
                    visible_overlay.clear();
                    visible_record_overlay.clear();
                }
                _ => {}
            }

            let mut phase_directives = Vec::new();
            for registered in systems.iter().filter(|registered| {
                registered.contract.phase == phase
                    && boundary_system_due(
                        &registered.contract,
                        &request.cadences,
                        &calendar_marks,
                        !admitted_events.is_empty() || !admitted_ingress.is_empty(),
                    )
            }) {
                self.boundary_profiler
                    .enter(super::BoundaryEnginePhase::SystemDispatch);
                let reader = format!("{}.{}", registered.plugin, registered.contract.name);
                let (view_current, view_now) = if phase <= BoundaryPhase::InvariantValidation {
                    (&boundary_snapshot, boundary_time)
                } else {
                    (&self.state.current, self.state.scheduler.now)
                };
                // Nothing claims a draw ID between here and the commit
                // of the draws of this boundary, which follow in the order
                // they were made.
                let first_draw_id = u64::try_from(pending_random_draws.len())
                    .ok()
                    .and_then(|made| self.state.counters.next_random_draw_id.checked_add(made))
                    .unwrap_or(u64::MAX);
                let random_session = random::RandomSession::new(
                    &random_overlay,
                    &registered.contract.random_streams,
                    boundary_snapshot.root_seed,
                    &registered.plugin,
                    &keyed_random_draws,
                )?
                .with_first_draw_id(first_draw_id)
                .with_keyed_draw_retirement(request.at, &registered.contract.keyed_draw_retirement);
                let proposal_evidence = proposal_evidence_refs(boundary_id, &evidence);
                let host_diagnostics = super::profile::HostDiagnosticSink::default();
                let view = SimulationView {
                    state: SimulationViewState::Boundary {
                        current: view_current,
                        now: view_now,
                        runtime: &self.state,
                    },
                    state_owners: &state_owners,
                    record_schemas: &record_schemas,
                    record_change_kinds: &self.plugins.record_change_kinds,
                    allowed_change_reads: Some(&registered.contract.record_change_reads),
                    reader: Some(&reader),
                    allowed_reads: Some(&registered.contract.reads),
                    allowed_ingress: Some(&admitted_ingress_index),
                    ingress_plugin: Some(&registered.plugin),
                    component_overlay: Some(&visible_overlay),
                    proposed_components: (phase == BoundaryPhase::InvariantValidation)
                        .then_some(&candidate_overlay),
                    record_overlay: Some(&visible_record_overlay),
                    proposed_records: (phase == BoundaryPhase::InvariantValidation)
                        .then_some(&candidate_record_overlay),
                    boundary_id: Some(boundary_id),
                    proposal_evidence: Some(&proposal_evidence),
                    knowledge_overlay: Some(&visible_knowledge_overlay),
                    knowledge_arrivals_overlay: Some(&visible_knowledge_arrivals),
                    knowledge_schemas: &self.plugins.knowledge_schemas,
                    knowledge_budget: knowledge_budget.remaining_for(&registered.plugin),
                    allocations: Some(&allocations),
                    allowed_reservations: Some(&registered.contract.reservation_reads),
                    random_session: Some(RefCell::new(random_session)),
                    plugin: Some(&registered.plugin),
                    archive_pin_owners: &self.plugins.archive_pin_owners,
                    archive_pin_participants: &self.plugins.archive_pin_participants,
                    archive_attachment: self.archive_attachment.as_ref(),
                    archive_scope_slot: Some(&archive_scope_slot),
                    own_archive_scope_slot: super::ArchiveScopeSlot::default(),
                    transitions: Some(&transition_ledger),
                    current_boundary: Some(&current_boundary),
                    boundary_schedule_horizon: registered.contract.boundary_schedule_horizon,
                    host_diagnostics: Some(&host_diagnostics),
                };
                let context = BoundaryContext {
                    boundary_id,
                    at: request.at,
                    phase,
                    plugin: registered.plugin.clone(),
                    system: registered.contract.name.clone(),
                    admitted_attempts: admitted_attempts.clone(),
                    admitted_commands: admitted_commands.clone(),
                    admitted_ingress: admitted_ingress.clone(),
                    admitted_events: admitted_events.clone(),
                    emitted_events: evidence
                        .emissions
                        .iter()
                        .map(|emission| emission.event)
                        .collect(),
                };
                let handler_started = self.boundary_profiler.handler_started();
                let outcome =
                    catch_unwind(AssertUnwindSafe(|| (registered.handler)(&view, &context)));
                self.boundary_profiler.record_handler(
                    handler_started,
                    super::BoundaryHandlerKind::BoundarySystem,
                    Some(phase),
                    &registered.plugin,
                    &registered.contract.name,
                );
                // On `Ok` and on `Err`, before either is looked at, so a
                // boundary that fails keeps what its systems recorded.
                self.boundary_profiler.keep_host_diagnostics(
                    &host_diagnostics,
                    &super::profile::HostDiagnosticOrigin {
                        kind: super::BoundaryHandlerKind::BoundarySystem,
                        phase: Some(phase),
                        boundary_id: Some(boundary_id),
                        at: request.at,
                        plugin: &registered.plugin,
                        system: &registered.contract.name,
                    },
                );
                let proposal = outcome.map_err(|_| {
                    CanwuError::new(
                        ErrorCode::PluginPanicked,
                        format!(
                            "boundary system {}.{} panicked",
                            registered.plugin, registered.contract.name
                        ),
                    )
                })??;
                let random_execution = view
                    .finish_random_session()
                    .expect("boundary views always have a random session");
                // Registrations leave the proposal and staged transition
                // writes become ordinary directives of this system.
                let proposal = transition_ledger.admit(
                    &registered.plugin,
                    &registered.contract,
                    &self.plugins,
                    proposal,
                )?;
                super::evaluation::check_trace_budget(
                    evaluation_traces.len(),
                    &proposal.directives,
                    evaluation_limits,
                )?;
                let validated_knowledge = validate_boundary_proposal(
                    &registered.plugin,
                    &registered.contract,
                    view_current,
                    &boundary_snapshot.person_availability,
                    view_now,
                    &self.state,
                    boundary_id,
                    &evidence,
                    &self.plugins,
                    &visible_record_overlay,
                    &visible_knowledge_overlay,
                    &proposal,
                    &random_execution.draws,
                )?;
                knowledge_budget.charge(&registered.plugin, validated_knowledge.usage)?;
                let mut validated_publications = validated_knowledge.publications.into_iter();
                person_writes.stage(
                    &registered.plugin,
                    &registered.contract.name,
                    &proposal.directives,
                )?;
                keyed_random_draws = random_execution.keyed;
                random_overlay.extend(random_execution.states);
                pending_random_draws.extend(random_execution.draws.into_iter().map(|draw| {
                    PendingBoundaryRandomDraw {
                        plugin: registered.plugin.clone(),
                        system: registered.contract.name.clone(),
                        draw,
                    }
                }));
                offers.extend(
                    proposal
                        .offers
                        .into_iter()
                        .map(|offer| PendingReservationOffer {
                            plugin: registered.plugin.clone(),
                            system: registered.contract.name.clone(),
                            offer,
                        }),
                );
                requests.extend(proposal.requests.into_iter().map(|request| {
                    PendingReservationRequest {
                        reservation: ReservationRef::new(
                            &registered.plugin,
                            &registered.contract.name,
                            &request.request,
                        ),
                        request,
                    }
                }));
                // Traces are evidence, not state: they leave the directive
                // stream here and are recorded on the boundary record.
                let mut state_directives = Vec::with_capacity(proposal.directives.len());
                let mut traces = Vec::new();
                for directive in proposal.directives {
                    match directive {
                        BoundaryDirective::RecordEvaluationTrace { trace } => traces.push(trace),
                        directive => state_directives.push(directive),
                    }
                }
                super::evaluation::stage_traces(
                    &mut evaluation_traces,
                    &registered.plugin,
                    &registered.contract,
                    traces,
                );
                phase_directives.extend(state_directives.into_iter().map(|directive| {
                    // Created persons commit at the end of the boundary and
                    // become visible to systems at the next boundary.
                    let visibility = if matches!(directive, BoundaryDirective::CreatePerson { .. })
                    {
                        StateVisibility::NextBoundary
                    } else {
                        registered.contract.visibility
                    };
                    // Validation returned one result per publication, in
                    // directive order.
                    let knowledge =
                        if matches!(directive, BoundaryDirective::PublishKnowledge { .. }) {
                            validated_publications.next()
                        } else {
                            None
                        };
                    StagedBoundaryDirective {
                        plugin: registered.plugin.clone(),
                        system: registered.contract.name.clone(),
                        phase,
                        visibility,
                        directive,
                        knowledge,
                    }
                }));
            }
            self.boundary_profiler
                .enter(super::BoundaryEnginePhase::Staging);
            transition_ledger.close_phase();

            let (knowledge_directives, mut phase_directives) =
                partition_knowledge_directives(phase_directives);
            if !knowledge_directives.is_empty()
                && !matches!(
                    phase,
                    BoundaryPhase::PerceptionAndAttentionRefresh
                        | BoundaryPhase::PerspectiveAndReportMaterialization
                )
            {
                return Err(CanwuError::new(
                    ErrorCode::UndeclaredKnowledgeWrite,
                    "knowledge publication is allowed only in phases 4 and 13",
                ));
            }

            match phase {
                BoundaryPhase::PerceptionAndAttentionRefresh => {
                    if !phase_directives.is_empty() {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidBoundary,
                            "phase 4 accepts knowledge publications but no ordinary directives",
                        ));
                    }
                    self.boundary_profiler
                        .enter(super::BoundaryEnginePhase::Knowledge);
                    self.stage_knowledge_publications(
                        phase,
                        knowledge_directives,
                        &mut KnowledgeStage {
                            visible: &mut visible_knowledge_overlay,
                            visible_arrivals: &mut visible_knowledge_arrivals,
                            pending: &mut pending_knowledge_changes,
                            digests: &mut pending_knowledge_digests,
                            correlations: &mut knowledge_correlations,
                            next_locals: &mut knowledge_next_locals,
                        },
                    )?;
                }
                BoundaryPhase::ReservationAndAllocation => {
                    let result = allocate_reservations(
                        std::mem::take(&mut offers),
                        std::mem::take(&mut requests),
                    )?;
                    allocations = result.by_reservation;
                    allocation_records = result.records;
                    reservation_offer_records = result.offers;
                    reservation_request_records = result.requests;
                }
                BoundaryPhase::DomainDeltaProposal => {
                    let record_context = BoundaryRecordOverlayContext {
                        current: &boundary_snapshot,
                        now: boundary_time,
                        scheduled_actions: &self.state.scheduler.actions,
                        run_configuration: &self.state.metadata.run_configuration,
                        schemas: &record_schemas,
                    };
                    let prepared = if record_writes_are_same_boundary(&phase_directives)
                        && candidate_record_overlay.is_empty()
                        && visible_record_overlay.is_empty()
                    {
                        // Every record write is visible in this boundary, so
                        // the candidate overlay would apply the same requests
                        // to the same store as the visible overlay.
                        let prepared = extend_boundary_record_overlay_taking_payloads(
                            &record_context,
                            &mut visible_record_overlay,
                            &mut phase_directives,
                        )?;
                        candidate_record_overlay.clone_from(&visible_record_overlay);
                        extend_boundary_candidate_overlay(
                            &boundary_snapshot,
                            &candidate_record_overlay,
                            &mut candidate_overlay,
                            &phase_directives,
                        )?;
                        prepared
                    } else {
                        extend_boundary_record_candidate_overlay(
                            &record_context,
                            &mut candidate_record_overlay,
                            &phase_directives,
                        )?;
                        extend_boundary_candidate_overlay(
                            &boundary_snapshot,
                            &candidate_record_overlay,
                            &mut candidate_overlay,
                            &phase_directives,
                        )?;
                        extend_boundary_record_overlay(
                            &record_context,
                            &mut visible_record_overlay,
                            &phase_directives,
                        )?
                    };
                    // The phase-9 commit reuses this stage, and the payloads of
                    // its drafts have moved into it. No step between here and
                    // that commit may change record or entity state or read
                    // the payloads of these phase-7 record directives.
                    if prepared.is_some() {
                        prepared_ordinary_records = prepared;
                    }
                    extend_boundary_overlay(
                        &boundary_snapshot,
                        &visible_record_overlay,
                        &mut visible_overlay,
                        &phase_directives,
                    )?;
                    ordinary.extend(phase_directives);
                }
                BoundaryPhase::HistoricalCandidateEvaluation => {
                    let record_context = BoundaryRecordOverlayContext {
                        current: &self.state.current,
                        now: self.state.scheduler.now,
                        scheduled_actions: &self.state.scheduler.actions,
                        run_configuration: &self.state.metadata.run_configuration,
                        schemas: &record_schemas,
                    };
                    let prepared = extend_boundary_record_overlay(
                        &record_context,
                        &mut visible_record_overlay,
                        &phase_directives,
                    )?;
                    // The phase-11 commit reuses this stage while the store keeps
                    // the roots it started from; payloads were not moved.
                    if prepared.is_some() {
                        prepared_transition_records = prepared;
                    }
                    extend_boundary_overlay(
                        &self.state.current,
                        &visible_record_overlay,
                        &mut visible_overlay,
                        &phase_directives,
                    )?;
                    transitions.extend(phase_directives);
                }
                BoundaryPhase::StrategicAggregation
                | BoundaryPhase::PerspectiveAndReportMaterialization => {
                    if phase == BoundaryPhase::PerspectiveAndReportMaterialization {
                        self.boundary_profiler
                            .enter(super::BoundaryEnginePhase::Knowledge);
                        self.stage_knowledge_publications(
                            phase,
                            knowledge_directives,
                            &mut KnowledgeStage {
                                visible: &mut visible_knowledge_overlay,
                                visible_arrivals: &mut visible_knowledge_arrivals,
                                pending: &mut pending_knowledge_changes,
                                digests: &mut pending_knowledge_digests,
                                correlations: &mut knowledge_correlations,
                                next_locals: &mut knowledge_next_locals,
                            },
                        )?;
                        self.boundary_profiler
                            .enter(super::BoundaryEnginePhase::Staging);
                    }
                    let (same_boundary, next_boundary) =
                        partition_boundary_visibility(phase_directives);
                    self.apply_boundary_stage(
                        boundary_id,
                        correlation_id,
                        same_boundary,
                        None,
                        &mut evidence,
                    )?;
                    deferred.extend(next_boundary);
                }
                _ if !phase_directives.is_empty() => {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        format!("boundary phase {phase:?} cannot produce state directives"),
                    ));
                }
                _ => {}
            }
        }

        self.apply_boundary_stage(boundary_id, correlation_id, deferred, None, &mut evidence)?;
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Knowledge);
        self.commit_knowledge_publications(
            boundary_id,
            correlation_id,
            &pending_knowledge_changes,
            &pending_knowledge_digests,
            &mut evidence.emissions,
        )?;
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Journal);
        let PendingBoundaryEvidence {
            changes,
            record_changes,
            record_change_encodings,
            emissions,
            mut generated_ingress,
            random_decisions,
            mut person_availability_changes,
            created_persons,
        } = evidence;
        self.invalidate_commitments(CommitmentDomains::RANDOM_STREAMS);
        self.state.current.random_streams = random_overlay;
        let mut random_outcomes = BTreeMap::new();
        for pending in &random_decisions {
            let ticket = self
                .state
                .current
                .decisions
                .ticket(pending.resolution.ticket_id)
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidDecision,
                        "random decision ticket disappeared before boundary commit",
                    )
                })?;
            let option_id = random_resolution_selection(ticket, &pending.resolution)?;
            let previous = random_outcomes.insert(
                (
                    pending.resolution.sample.stream.clone(),
                    pending.resolution.sample.address.clone(),
                ),
                RandomDrawOutcome::DecisionSelection {
                    ticket_id: ticket.id,
                    ticket_version: ticket.version,
                    option_id,
                },
            );
            if previous.is_some() {
                return Err(CanwuError::new(
                    ErrorCode::InvalidRandomDraw,
                    "one random draw cannot resolve multiple decisions",
                ));
            }
        }
        let committed_random_draws = self.append_boundary_random_draws(
            boundary_id,
            correlation_id,
            pending_random_draws,
            random_outcomes,
        )?;
        self.state.evidence.keyed_draws = keyed_random_draws;
        self.materialize_boundary_random_decisions(
            boundary_id,
            &random_decisions,
            &committed_random_draws,
            &mut generated_ingress,
        )?;
        self.cancel_unavailable_person_tickets(&mut person_availability_changes)?;
        let transition_evidence = transition_ledger.finish();
        if !transition_evidence.registered.is_empty() || !transition_evidence.audits.is_empty() {
            self.invalidate_commitments(CommitmentDomains::SCHEDULER);
            self.state.scheduler.transition_manifests = transition_evidence.pending;
        }
        let random_draws = committed_random_draws
            .iter()
            .map(|draw| draw.id)
            .collect::<Vec<_>>();
        self.state.metadata.plugin_registration_closed = true;
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Hashing);
        let state_hash = self.compute_boundary_state_hash_for(state_hash_format)?;
        let previous_hash = self
            .state
            .evidence
            .boundary_head_hash()
            .map_or_else(|| GENESIS_BOUNDARY_HASH.to_owned(), str::to_owned);
        // Chains from the last boundary, retained or archived: a seal or a
        // release drops the retained boundaries but not their root.
        let previous_maintenance_root = self.state.evidence.maintenance_head_root();
        let maintenance_terminal_root =
            if previous_maintenance_root.is_some() || !maintenance_changes.is_empty() {
                Some(canonical_hash(
                    "canwu.maintenance.terminal-root.v1",
                    &(
                        previous_maintenance_root.unwrap_or(GENESIS_BOUNDARY_HASH),
                        &maintenance_changes,
                    ),
                )?)
            } else {
                None
            };
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Journal);
        // The receipt counts the changes; the boundary record owns them, so
        // no record or component value is copied to journal it.
        let change_count = changes.len();
        let record_change_count = record_changes.len();
        let knowledge_batch_count = pending_knowledge_changes.len();
        let knowledge_record_count = pending_knowledge_changes
            .iter()
            .map(|change| change.records.len())
            .sum();
        let knowledge_entry_count = pending_knowledge_changes
            .iter()
            .map(BoundaryKnowledgeChange::entry_count)
            .sum();
        let mut record = BoundaryRecord {
            id: boundary_id,
            at: request.at,
            correlation_id,
            cadences: request.cadences,
            calendar_marks,
            admitted_attempts,
            admitted_commands,
            admitted_ingress,
            generated_ingress: generated_ingress.clone(),
            admitted_events,
            reservation_offers: reservation_offer_records,
            reservation_requests: reservation_request_records,
            allocations: allocation_records.clone(),
            random_draws: random_draws.clone(),
            changes,
            record_changes,
            // The changes share their bodies with the ledger.
            knowledge_changes: pending_knowledge_changes,
            maintenance_changes,
            maintenance_terminal_root,
            person_availability_changes,
            created_persons: created_persons.clone(),
            evaluation_traces,
            transition_manifests: transition_evidence.registered,
            transition_audits: transition_evidence.audits.clone(),
            seat_rebindings: seat_rebindings.clone(),
            emissions: emissions.clone(),
            state_hash: Some(state_hash),
            previous_hash,
            hash: String::new(),
        };
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Hashing);
        record.hash = compute_boundary_hash_with(
            &record,
            Some(&record_change_encodings),
            Some(&pending_knowledge_digests),
        )?;
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Journal);
        let boundary_hash = record.hash.clone();
        let record_change_window = self.state.metadata.run_configuration.record_change_window();
        self.state.scheduler.record_changes.record_boundary(
            record.id,
            &record.record_changes,
            record_change_window,
            &self.plugins.record_change_kinds,
        );
        self.state.evidence.boundaries.push(record);
        super::boundary_window::record_settled_boundary(
            &mut self.state.scheduler,
            current_boundary,
            boundary_schedule_horizon,
        );
        self.state.counters.admitted_attempt_count = admitted_attempt_count;
        self.state.counters.admitted_command_count = admitted_command_count;
        self.state.counters.admitted_event_count = admitted_event_count;
        self.advance_state_revision()?;
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Hashing);
        self.refresh_checkpoint_hash()?;
        self.boundary_profiler
            .enter(super::BoundaryEnginePhase::Journal);
        Ok(BoundaryReceipt {
            boundary_id,
            settled_at: request.at,
            emitted_events: emissions
                .into_iter()
                .map(|emission| emission.event)
                .collect(),
            generated_ingress: generated_ingress
                .into_iter()
                .map(|generation| generation.ingress)
                .collect(),
            random_draws,
            boundary_hash,
            change_count,
            record_change_count,
            knowledge_batch_count,
            knowledge_record_count,
            knowledge_entry_count,
            allocations: allocation_records,
            created_persons: created_persons
                .iter()
                .map(super::CreatedPerson::from)
                .collect(),
            transition_audits: transition_evidence.audits,
            seat_rebindings,
        })
    }

    /// Checks the `expected_post` versions of the transition manifests
    /// committed in this boundary. Same-boundary phase-10 writes are already
    /// committed; the deferred next-boundary record writes of phases 7 and 10
    /// are applied to a candidate overlay in the order the end-of-boundary
    /// stage applies them. Phase-12 and phase-13 writes are not yet proposed,
    /// so they may still change a checked record afterwards.
    fn check_transition_post_versions(
        &self,
        ledger: &mut super::transitions::BoundaryTransitionLedger,
        record_schemas: &records::DomainRecordSchemas,
        deferred: &[StagedBoundaryDirective],
    ) -> Result<(), CanwuError> {
        let mut candidate = BTreeMap::new();
        extend_boundary_record_candidate_overlay(
            &BoundaryRecordOverlayContext {
                current: &self.state.current,
                now: self.state.scheduler.now,
                scheduled_actions: &self.state.scheduler.actions,
                run_configuration: &self.state.metadata.run_configuration,
                schemas: record_schemas,
            },
            &mut candidate,
            deferred,
        )?;
        ledger.check_expected_post(&|record| {
            candidate
                .get(record)
                .map(std::sync::Arc::as_ref)
                .or_else(|| self.state.current.domain_records.get(record))
                .map(|record| record.version)
        })
    }

    fn apply_boundary_stage(
        &mut self,
        boundary_id: BoundaryId,
        correlation_id: u64,
        directives: Vec<StagedBoundaryDirective>,
        prepared: Option<PreparedRecordStage>,
        evidence: &mut PendingBoundaryEvidence,
    ) -> Result<(), CanwuError> {
        // A profiled boundary counts this stage as commit time and returns
        // to its caller's engine phase afterwards. A failed stage fails the
        // boundary, whose profile is discarded.
        let resume = self
            .boundary_profiler
            .enter(super::BoundaryEnginePhase::Commit);
        let random_decision_count = directives
            .iter()
            .filter(|staged| {
                matches!(
                    &staged.directive,
                    BoundaryDirective::ResolveDecisionRandomly { .. }
                )
            })
            .count();
        if evidence
            .random_decisions
            .len()
            .checked_add(random_decision_count)
            .is_none_or(|count| count > 1)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                "one boundary may generate at most one random decision resolution",
            ));
        }
        let changes = &mut evidence.changes;
        let record_changes = &mut evidence.record_changes;
        let record_change_encodings = &mut evidence.record_change_encodings;
        let emissions = &mut evidence.emissions;
        let generated_ingress = &mut evidence.generated_ingress;
        let mutation_requests: Vec<_> = directives
            .iter()
            .filter_map(|staged| match &staged.directive {
                BoundaryDirective::MutateRecord { mutation, summary } => {
                    Some(records::DomainMutationRequest {
                        payload: None,
                        plugin: &staged.plugin,
                        system: &staged.system,
                        visibility: staged.visibility,
                        mutation,
                        summary,
                    })
                }
                BoundaryDirective::SetComponent { .. }
                | BoundaryDirective::Emit { .. }
                | BoundaryDirective::ScheduleIngress { .. }
                | BoundaryDirective::SchedulePluginIngress { .. }
                | BoundaryDirective::ResolveDecisionRandomly { .. }
                | BoundaryDirective::PublishKnowledge { .. }
                | BoundaryDirective::SetPersonAvailability { .. }
                | BoundaryDirective::CreatePerson { .. }
                | BoundaryDirective::CancelPluginIngress { .. }
                | BoundaryDirective::RecordEvaluationTrace { .. }
                | BoundaryDirective::RegisterTransitionManifest { .. }
                | BoundaryDirective::StageTransitionWrite { .. } => None,
            })
            .collect();
        let mut stage_record_changes = BTreeMap::new();
        if !mutation_requests.is_empty() {
            let prepared = match prepared {
                Some(prepared)
                    if prepared
                        .prepared_for(&self.state.current.domain_records, &mutation_requests) =>
                {
                    Some(prepared)
                }
                // The drafts no longer hold their payloads, so the stage
                // cannot be applied again; an engine invariant failed.
                Some(prepared) if prepared.payloads_taken => {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        "a prepared domain-record stage no longer matches its commit",
                    ));
                }
                Some(_) | None => None,
            };
            let applied = if let Some(prepared) = prepared {
                #[cfg(debug_assertions)]
                {
                    let mut requests = mutation_requests;
                    for request in &mut requests {
                        request.payload = prepared
                            .taken_payloads
                            .get(request.mutation.target())
                            .cloned();
                    }
                    let expected = records::apply_mutation_bundle_cow(
                        &self.state.current.domain_records,
                        &self.plugins.record_schemas,
                        self.state.scheduler.now,
                        &|entity| runtime_entity_exists(&self.state, entity),
                        requests,
                    )?;
                    assert_eq!(
                        expected.records.roots(),
                        prepared.applied.records.roots(),
                        "a prepared record stage must equal its commit"
                    );
                    assert!(
                        expected.changes == prepared.applied.changes,
                        "a prepared record stage must equal its commit"
                    );
                }
                prepared.applied
            } else {
                records::apply_mutation_bundle_cow(
                    &self.state.current.domain_records,
                    &self.plugins.record_schemas,
                    self.state.scheduler.now,
                    &|entity| runtime_entity_exists(&self.state, entity),
                    mutation_requests,
                )?
            };
            let first_index = record_changes.len();
            for (offset, change) in applied.changes.iter().enumerate() {
                let index = first_index.checked_add(offset).ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::IdentifierExhausted,
                        "boundary record-change index exceeds the persistent identifier space",
                    )
                })?;
                let index = u64::try_from(index).map_err(|_| {
                    CanwuError::new(
                        ErrorCode::IdentifierExhausted,
                        "boundary record-change index exceeds the persistent identifier space",
                    )
                })?;
                index_current_domain_record_version(&mut self.state, boundary_id, index, change);
                // The change itself is read back from the evidence below.
                stage_record_changes.insert(
                    change.current.reference.clone(),
                    (index, first_index + offset),
                );
            }
            release_domain_record_markers(&mut self.state, &applied.released);
            self.invalidate_commitments(CommitmentDomains::DOMAIN_RECORDS);
            self.state.current.domain_records = applied.records;
            record_changes.extend(applied.changes);
            record_change_encodings.extend(applied.encodings);
        }

        for staged in &directives {
            let unavailable = match &staged.directive {
                BoundaryDirective::SetComponent { entity, .. } => {
                    (!runtime_entity_exists(&self.state, entity)).then_some(entity)
                }
                BoundaryDirective::Emit { affected, .. } => affected
                    .iter()
                    .find(|entity| !runtime_entity_exists(&self.state, entity)),
                BoundaryDirective::ScheduleIngress { affected, .. } => affected
                    .iter()
                    .find(|entity| !runtime_entity_identity_exists(&self.state, entity)),
                BoundaryDirective::SchedulePluginIngress { affected, .. } => affected
                    .iter()
                    .find(|entity| !runtime_entity_identity_exists(&self.state, entity)),
                BoundaryDirective::MutateRecord { .. }
                | BoundaryDirective::ResolveDecisionRandomly { .. }
                | BoundaryDirective::PublishKnowledge { .. }
                | BoundaryDirective::SetPersonAvailability { .. }
                | BoundaryDirective::CreatePerson { .. }
                | BoundaryDirective::CancelPluginIngress { .. }
                | BoundaryDirective::RecordEvaluationTrace { .. }
                | BoundaryDirective::RegisterTransitionManifest { .. }
                | BoundaryDirective::StageTransitionWrite { .. } => None,
            };
            if let Some(entity) = unavailable {
                return Err(CanwuError::new(
                    ErrorCode::EntityNotFound,
                    format!(
                        "boundary stage {}.{} references unavailable entity {entity}",
                        staged.plugin, staged.system
                    ),
                )
                .with_entity(entity.clone()));
            }
        }

        for staged in directives {
            match staged.directive {
                BoundaryDirective::SetComponent {
                    state,
                    entity,
                    component,
                    value,
                    summary,
                } => {
                    let key = component_key(&staged.plugin, &state, &entity, &component);
                    self.invalidate_commitments(CommitmentDomains::PLUGIN_COMPONENTS);
                    let previous = self
                        .state
                        .current
                        .plugin_components
                        .get(&key)
                        .map(|record| record.value.clone());
                    self.state.current.plugin_components.insert(
                        Arc::new(key),
                        Arc::new(PluginComponentRecord {
                            plugin: staged.plugin.clone(),
                            state: state.clone(),
                            entity: entity.clone(),
                            component: component.clone(),
                            value: value.clone(),
                        }),
                    );
                    let change_index = u64::try_from(changes.len()).map_err(|_| {
                        CanwuError::new(
                            ErrorCode::IdentifierExhausted,
                            "boundary change index exceeds the persistent identifier space",
                        )
                    })?;
                    changes.push(BoundaryChange {
                        plugin: staged.plugin.clone(),
                        system: staged.system.clone(),
                        state,
                        entity: entity.clone(),
                        component: component.clone(),
                        previous,
                        value,
                        visibility: staged.visibility,
                        summary: summary.clone(),
                    });
                    let event = self.append_event(
                        EventKind::plugin(staged.plugin.clone(), format!("{component}_changed")),
                        vec![entity],
                        summary,
                        Some(CauseRef::Boundary(boundary_id)),
                        correlation_id,
                    )?;
                    emissions.push(BoundaryEmission {
                        plugin: staged.plugin,
                        system: staged.system,
                        event: event.id,
                        kind: BoundaryEmissionKind::Change { change_index },
                    });
                }
                BoundaryDirective::MutateRecord { mutation, .. } => {
                    let Some((change_index, position)) =
                        stage_record_changes.get(mutation.target())
                    else {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidBoundary,
                            "record mutation is missing its committed change evidence",
                        ));
                    };
                    let change = &record_changes[*position];
                    let event = self.append_event(
                        EventKind::plugin(staged.plugin.clone(), change.operation.event_type()),
                        record_change_affected_entities(change),
                        change.summary.clone(),
                        Some(CauseRef::Boundary(boundary_id)),
                        correlation_id,
                    )?;
                    emissions.push(BoundaryEmission {
                        plugin: staged.plugin,
                        system: staged.system,
                        event: event.id,
                        kind: BoundaryEmissionKind::RecordChange {
                            change_index: *change_index,
                        },
                    });
                }
                BoundaryDirective::Emit {
                    event_type,
                    summary,
                    affected,
                } => {
                    let event = self.append_event(
                        EventKind::plugin(staged.plugin.clone(), event_type),
                        affected,
                        summary,
                        Some(CauseRef::Boundary(boundary_id)),
                        correlation_id,
                    )?;
                    emissions.push(BoundaryEmission {
                        plugin: staged.plugin,
                        system: staged.system,
                        event: event.id,
                        kind: BoundaryEmissionKind::Explicit,
                    });
                }
                BoundaryDirective::PublishKnowledge { .. } => {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        "knowledge publication execution is not enabled in this runtime slice",
                    ));
                }
                BoundaryDirective::ScheduleIngress {
                    after,
                    packet_type,
                    priority,
                    payload,
                    mut affected,
                } => {
                    self.ensure_canonical_ingress_can_start()?;
                    let descriptor = self
                        .plugins
                        .ingress
                        .get(&(staged.plugin.clone(), packet_type.clone()))
                        .ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::InvalidPayload,
                                format!(
                                    "boundary system {}.{} scheduled undeclared ingress type {packet_type}",
                                    staged.plugin, staged.system
                                ),
                            )
                        })?
                        .clone();
                    descriptor.payload_schema.validate(&payload)?;
                    affected.sort();
                    affected.dedup();
                    let due_at = self.state.scheduler.now.checked_add(after).ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidDuration,
                            "boundary-generated ingress exceeds the supported time range",
                        )
                    })?;
                    let receipt = self.append_boundary_ingress(
                        due_at,
                        descriptor.class,
                        priority,
                        IngressPayload::Plugin {
                            plugin: staged.plugin.clone(),
                            packet_type,
                            payload,
                            affected_entities: affected,
                            archive_retention: Vec::new(),
                        },
                        Some(CauseRef::Boundary(boundary_id)),
                    )?;
                    generated_ingress.push(BoundaryIngressGeneration {
                        ingress: receipt.ingress_id,
                        plugin: staged.plugin,
                        system: staged.system,
                        phase: staged.phase,
                        visibility: staged.visibility,
                    });
                }
                BoundaryDirective::SchedulePluginIngress {
                    target_plugin,
                    after,
                    packet_type,
                    priority,
                    payload,
                    mut affected,
                } => {
                    self.ensure_canonical_ingress_can_start()?;
                    let descriptor = self
                        .plugins
                        .ingress
                        .get(&(target_plugin.clone(), packet_type.clone()))
                        .ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::InvalidPayload,
                                format!(
                                    "boundary system {}.{} scheduled undeclared target ingress {}.{packet_type}",
                                    staged.plugin, staged.system, target_plugin
                                ),
                            )
                        })?
                        .clone();
                    descriptor.payload_schema.validate(&payload)?;
                    affected.sort();
                    affected.dedup();
                    let due_at = self.state.scheduler.now.checked_add(after).ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidDuration,
                            "boundary-generated cross-plugin ingress exceeds the supported time range",
                        )
                    })?;
                    let receipt = self.append_boundary_ingress(
                        due_at,
                        descriptor.class,
                        priority,
                        IngressPayload::Plugin {
                            plugin: target_plugin,
                            packet_type,
                            payload,
                            affected_entities: affected,
                            archive_retention: Vec::new(),
                        },
                        Some(CauseRef::Boundary(boundary_id)),
                    )?;
                    generated_ingress.push(BoundaryIngressGeneration {
                        ingress: receipt.ingress_id,
                        plugin: staged.plugin,
                        system: staged.system,
                        phase: staged.phase,
                        visibility: staged.visibility,
                    });
                }
                BoundaryDirective::CancelPluginIngress { ingress_id, reason } => {
                    self.ensure_canonical_ingress_can_start()?;
                    let cancelled_in_this_boundary = generated_ingress.iter().any(|generation| {
                        self.state
                            .evidence
                            .retained_ingress(generation.ingress)
                            .is_some_and(|record| {
                                matches!(
                                    record.payload,
                                    IngressPayload::PluginCancellation { cancelled, .. }
                                        if cancelled == ingress_id
                                )
                            })
                    });
                    if cancelled_in_this_boundary {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidBoundary,
                            format!(
                                "multiple boundary proposals cancel ingress {ingress_id}; boundary system {}.{} must not repeat a cancellation",
                                staged.plugin, staged.system
                            ),
                        ));
                    }
                    let target = self.plugin_ingress_cancellation_target(
                        ingress_id,
                        IngressCancellationAuthority::BoundarySystem,
                        PluginIngressCancellationProof {
                            permit: None,
                            replay: false,
                            boundary_plugin: Some(&staged.plugin),
                            current_generations: generated_ingress,
                        },
                        &reason,
                    )?;
                    let receipt = self.append_boundary_ingress_cancellation(
                        target,
                        IngressCancellationAuthority::BoundarySystem,
                        reason,
                        Some(CauseRef::Boundary(boundary_id)),
                    )?;
                    generated_ingress.push(BoundaryIngressGeneration {
                        ingress: receipt.ingress_id,
                        plugin: staged.plugin,
                        system: staged.system,
                        phase: staged.phase,
                        visibility: staged.visibility,
                    });
                }
                BoundaryDirective::ResolveDecisionRandomly { resolution } => {
                    evidence
                        .random_decisions
                        .push(PendingRandomDecisionResolution {
                            plugin: staged.plugin,
                            system: staged.system,
                            phase: staged.phase,
                            visibility: staged.visibility,
                            resolution,
                        });
                }
                BoundaryDirective::SetPersonAvailability {
                    person,
                    availability,
                    summary,
                } => {
                    let change = self.apply_person_availability(
                        (
                            &staged.plugin,
                            &staged.system,
                            staged.phase,
                            staged.visibility,
                        ),
                        person,
                        availability,
                        summary,
                    )?;
                    evidence.person_availability_changes.push(change);
                }
                BoundaryDirective::CreatePerson {
                    draft,
                    correlation,
                    summary,
                } => {
                    let creation = self.apply_person_creation(
                        &staged.plugin,
                        &staged.system,
                        draft,
                        correlation,
                        summary,
                    )?;
                    evidence.created_persons.push(creation);
                }
                BoundaryDirective::RecordEvaluationTrace { .. } => {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        "evaluation traces are boundary evidence and never reach a commit stage",
                    ));
                }
                BoundaryDirective::RegisterTransitionManifest { .. }
                | BoundaryDirective::StageTransitionWrite { .. } => {
                    return Err(transition_directive_not_admitted(
                        &staged.plugin,
                        &staged.system,
                    ));
                }
            }
        }
        validate_runtime_domain_dependents(&self.state)?;
        self.boundary_profiler.enter(resume);
        Ok(())
    }

    fn materialize_boundary_random_decisions(
        &mut self,
        boundary_id: BoundaryId,
        pending: &[PendingRandomDecisionResolution],
        committed_draws: &[CommittedBoundaryRandomDraw],
        generated_ingress: &mut Vec<BoundaryIngressGeneration>,
    ) -> Result<(), CanwuError> {
        let expected_revision = self.revision().checked_add(1).ok_or_else(|| {
            CanwuError::new(
                ErrorCode::IdentifierExhausted,
                "random decision target revision is exhausted",
            )
        })?;
        let draws = committed_draws
            .iter()
            .map(|draw| ((draw.stream.clone(), draw.address.clone()), draw.id))
            .collect::<BTreeMap<_, _>>();
        for pending in pending {
            let resolution = &pending.resolution;
            let draw_id = draws
                .get(&(
                    resolution.sample.stream.clone(),
                    resolution.sample.address.clone(),
                ))
                .copied()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidRandomDraw,
                        "random decision draw was not committed by its source boundary",
                    )
                })?;
            let ticket = self
                .state
                .current
                .decisions
                .ticket(resolution.ticket_id)
                .cloned()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidDecision,
                        "random decision ticket disappeared before ingress generation",
                    )
                })?;
            let controller = self
                .state
                .current
                .decisions
                .controller(&resolution.controller_id)
                .cloned()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidDecision,
                        "random decision controller disappeared before ingress generation",
                    )
                })?;
            let option_id = random_resolution_selection(&ticket, resolution)?;
            let option = ticket.option(&option_id).ok_or_else(|| {
                CanwuError::new(
                    ErrorCode::InvalidDecision,
                    "random decision selected an unavailable option",
                )
            })?;
            let due_at = self.state.scheduler.now;
            let command = match &option.action {
                DecisionAction::Command { command } => {
                    let request_id = resolution.command_request_id.ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidDecision,
                            "random decision command option lacks a command request ID",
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
                        expected_revision,
                        CommandEnvelope::new(
                            super::decision::controller_issuer(&controller),
                            command,
                        )
                        .with_authority(super::decision::controller_authority(&controller))
                        .at_time(due_at),
                    ))
                }
                DecisionAction::None => None,
            };
            let random = Some(DecisionRandomEvidence {
                draw_id,
                value: resolution.sample.value,
                upper_exclusive: resolution.sample.upper_exclusive,
                option_weights: resolution.option_weights.clone(),
            });
            let outcome = DecisionOutcome::Selected {
                option_id: option_id.clone(),
            };
            let decision = match &resolution.tie_break {
                None => PolicyDecision {
                    outcome,
                    summary: random_policy_summary(&option_id),
                    evaluations: Vec::new(),
                    external: None,
                    random,
                    stage: None,
                    fired_guards: Vec::new(),
                },
                Some(pending) => PolicyDecision {
                    outcome,
                    summary: random_tie_break_summary(&option_id),
                    evaluations: pending.evaluations.clone(),
                    external: None,
                    random,
                    stage: Some(DecisionStage::Random),
                    fired_guards: pending.fired_guards.clone(),
                },
            };
            let mutation = DecisionMutation::Resolve {
                ticket_id: ticket.id,
                expected_version: ticket.version,
                controller_id: controller.id.clone(),
                policy: controller.policy.clone(),
                decision,
                command_request_id: resolution.command_request_id,
            };
            let mut request = DecisionIngressRequest::new(
                resolution.decision_request_id,
                expected_revision,
                mutation,
            );
            if let Some(command) = command {
                request = request.with_command(command);
            }
            let receipt = self.append_boundary_decision_ingress(
                boundary_id,
                due_at,
                resolution.priority,
                request,
            )?;
            generated_ingress.push(BoundaryIngressGeneration {
                ingress: receipt.ingress_id,
                plugin: pending.plugin.clone(),
                system: pending.system.clone(),
                phase: pending.phase,
                visibility: pending.visibility,
            });
        }
        Ok(())
    }

    /// Stages the knowledge publications of one phase, in dispatch order:
    /// one global ID per body, one local ID per holder entry from the
    /// holder's counter, one `Arc` per body shared by the overlay, the
    /// journal, and the ledger, and the digests validation computed.
    fn stage_knowledge_publications(
        &mut self,
        phase: BoundaryPhase,
        directives: Vec<StagedBoundaryDirective>,
        stage: &mut KnowledgeStage<'_>,
    ) -> Result<(), CanwuError> {
        let learned_at = self.state.scheduler.now;
        for staged in directives {
            let BoundaryDirective::PublishKnowledge {
                visibility,
                producer_correlation,
                supersession,
                groups,
                summary,
            } = staged.directive
            else {
                return Err(CanwuError::new(
                    ErrorCode::InvalidBoundary,
                    "knowledge stage received an ordinary directive",
                ));
            };
            let Some(validated) = staged.knowledge else {
                return Err(CanwuError::new(
                    ErrorCode::InvalidBoundary,
                    "knowledge stage received an unvalidated publication",
                ));
            };
            if let Some(value) = &producer_correlation
                && !stage.correlations.insert((
                    staged.plugin.clone(),
                    staged.system.clone(),
                    value.clone(),
                ))
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidKnowledgeRecord,
                    "producer correlation is duplicated within one system and boundary",
                ));
            }
            let mut records = Vec::new();
            let mut digests = Vec::new();
            let mut holders = BTreeMap::<KnowledgeHolderRef, Vec<HolderEntry>>::new();
            if validated.groups.len() != groups.len() {
                return Err(knowledge_stage_misaligned());
            }
            for (group, validated) in groups.into_iter().zip(validated.groups) {
                let aligned = validated.digests.len() == group.records.len()
                    && match supersession {
                        KnowledgeSupersession::Explicit => {
                            group.holders.len() == 1 && validated.computed.is_empty()
                        }
                        KnowledgeSupersession::CurrentOnSubjects => {
                            validated.computed.len() == group.holders.len()
                                && validated
                                    .computed
                                    .iter()
                                    .all(|lists| lists.len() == group.records.len())
                        }
                    };
                if !aligned {
                    return Err(knowledge_stage_misaligned());
                }
                let mut computed = validated.computed.into_iter();
                let mut ids = Vec::with_capacity(group.records.len());
                let mut relations = Vec::with_capacity(group.records.len());
                for mut draft in group.records {
                    let (id, next_id) = claim_counter(
                        self.state.counters.next_knowledge_record_id,
                        "knowledge record ID",
                    )?;
                    self.state.counters.next_knowledge_record_id = next_id;
                    let id = KnowledgeRecordId::new(id);
                    relations.push((
                        std::mem::take(&mut draft.supersedes),
                        std::mem::take(&mut draft.contradicts),
                    ));
                    ids.push(id);
                    records.push(Arc::new(KnowledgeRecordBody {
                        id,
                        schema: draft.schema,
                        subjects: draft.subjects,
                        payload: draft.payload,
                        as_of: draft.as_of,
                        learned_at,
                        confidence_per_mille: draft.confidence_per_mille,
                        origin: draft.origin,
                    }));
                }
                digests.extend(validated.digests);
                let first = records.len() - ids.len();
                for holder in group.holders {
                    // Under `Explicit` the group has one holder, which takes
                    // the drafts' own lists; under `CurrentOnSubjects` each
                    // holder takes the lists computed for it.
                    let mut lists = computed.next().map(Vec::into_iter);
                    let committed = &self.state.current.knowledge.records;
                    let next_local = stage.next_locals.entry(holder.clone()).or_insert_with(|| {
                        committed
                            .get(&holder)
                            .map_or(1, |ledger| ledger.next_local().get())
                    });
                    let entries = holders.entry(holder.clone()).or_default();
                    for (draft_index, id) in ids.iter().enumerate() {
                        let local = *next_local;
                        *next_local = local.checked_add(1).ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::IdentifierExhausted,
                                "holder-local knowledge record ID space is exhausted",
                            )
                        })?;
                        let (supersedes, contradicts) = match lists.as_mut() {
                            None => std::mem::take(&mut relations[draft_index]),
                            Some(lists) => (
                                lists.next().ok_or_else(knowledge_stage_misaligned)?,
                                Vec::new(),
                            ),
                        };
                        let entry = HolderEntry {
                            record: *id,
                            local: canwu_core::HolderKnowledgeRecordId::new(local),
                            supersedes,
                            contradicts,
                        };
                        if visibility == StateVisibility::SameBoundary {
                            stage.visible_arrivals.add(
                                &holder,
                                &records[first + draft_index],
                                &entry,
                            );
                            stage.visible.entry(holder.clone()).or_default().insert(
                                *id,
                                (Arc::clone(&records[first + draft_index]), entry.clone()),
                            );
                        }
                        entries.push(entry);
                    }
                }
            }
            stage.pending.push(BoundaryKnowledgeChange {
                plugin: staged.plugin,
                system: staged.system,
                phase,
                producer_correlation,
                visibility,
                summary,
                supersession,
                records,
                holders: holders
                    .into_iter()
                    .map(|(holder, entries)| HolderPublication { holder, entries })
                    .collect(),
            });
            stage.digests.push(digests);
        }
        Ok(())
    }

    /// Commits the boundary's publications into a shared clone of the
    /// ledgers, then applies retention: in holder order, then ID order, each
    /// new entry of a schema that retires what it supersedes retires its
    /// targets, which drops their names and, at zero holders, their bodies.
    fn commit_knowledge_publications(
        &mut self,
        boundary_id: BoundaryId,
        correlation_id: u64,
        changes: &[BoundaryKnowledgeChange],
        digests: &[Vec<KnowledgeBodyDigest>],
        emissions: &mut Vec<BoundaryEmission>,
    ) -> Result<(), CanwuError> {
        if changes.is_empty() {
            return Ok(());
        }
        // The ledgers are persistent: this clone shares them, and each
        // insertion copies only the paths it changes. The boundary's
        // transaction checkpoint keeps the previous ledgers, so a later
        // failure restores them.
        let mut ledger = self.state.current.knowledge.records.clone();
        commit_knowledge_changes(
            &mut ledger,
            &self.plugins.knowledge_schemas,
            changes,
            digests,
        )?;
        ledger.refresh_commitment();
        std::sync::Arc::make_mut(&mut self.state.current.knowledge).records = ledger;
        self.invalidate_commitments(CommitmentDomains::KNOWLEDGE_RECORDS);
        for (index, change) in changes.iter().enumerate() {
            let published = knowledge_published(change)?;
            let affected = knowledge_published_affected(&published.holders);
            let event = self.append_event(
                published.into_kind(),
                affected,
                change.summary.clone(),
                Some(CauseRef::Boundary(boundary_id)),
                correlation_id,
            )?;
            emissions.push(BoundaryEmission {
                plugin: change.plugin.clone(),
                system: change.system.clone(),
                event: event.id,
                kind: BoundaryEmissionKind::KnowledgeChange {
                    change_index: u64::try_from(index).map_err(|_| {
                        CanwuError::new(
                            ErrorCode::IdentifierExhausted,
                            "knowledge change index exceeds identifier space",
                        )
                    })?,
                },
            });
        }
        Ok(())
    }

    pub(super) fn apply_directives(
        &mut self,
        plugin: &str,
        directives: Vec<SystemDirective>,
        allowed_writes: &[StateKey],
        cause: &CauseRef,
        correlation_id: u64,
    ) -> Result<(), CanwuError> {
        for directive in directives {
            match directive {
                SystemDirective::SetComponent {
                    state,
                    entity,
                    component,
                    value,
                    summary,
                } => {
                    let key = component_key(plugin, &state, &entity, &component);
                    self.invalidate_commitments(CommitmentDomains::PLUGIN_COMPONENTS);
                    self.state.current.plugin_components.insert(
                        Arc::new(key),
                        Arc::new(PluginComponentRecord {
                            plugin: plugin.to_owned(),
                            state,
                            entity: entity.clone(),
                            component: component.clone(),
                            value,
                        }),
                    );
                    self.emit(
                        EventKind::plugin(plugin, format!("{component}_changed")),
                        vec![entity],
                        summary,
                        Some(cause.clone()),
                        correlation_id,
                    )?;
                }
                SystemDirective::Emit {
                    event_type,
                    summary,
                    affected,
                } => {
                    self.emit(
                        EventKind::plugin(plugin, event_type),
                        affected,
                        summary,
                        Some(cause.clone()),
                        correlation_id,
                    )?;
                }
                SystemDirective::Schedule { after, directive } => {
                    let at = self.state.scheduler.now.checked_add(after).ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidDuration,
                            "plugin scheduled time exceeds the supported range",
                        )
                    })?;
                    self.schedule_at(
                        at,
                        ScheduledAction::PluginDirective {
                            plugin: plugin.to_owned(),
                            directive,
                            allowed_writes: allowed_writes.to_vec(),
                            cause: cause.clone(),
                            correlation_id,
                        },
                    )?;
                }
                SystemDirective::EnqueuePluginIngress {
                    after,
                    packet_type,
                    priority,
                    payload,
                    mut affected,
                } => {
                    self.ensure_canonical_ingress_can_start()?;
                    let descriptor = self
                        .plugins
                        .ingress
                        .get(&(plugin.to_owned(), packet_type.clone()))
                        .ok_or_else(|| {
                            CanwuError::new(
                                ErrorCode::InvalidPayload,
                                format!(
                                    "plugin command scheduled unregistered ingress type {plugin}.{packet_type}"
                                ),
                            )
                        })?
                        .clone();
                    descriptor.payload_schema.validate(&payload)?;
                    affected.sort();
                    affected.dedup();
                    if affected
                        .iter()
                        .any(|entity| !runtime_entity_identity_exists(&self.state, entity))
                    {
                        return Err(CanwuError::new(
                            ErrorCode::EntityNotFound,
                            "plugin command ingress references an unknown entity identity",
                        ));
                    }
                    let due_at = self.state.scheduler.now.checked_add(after).ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidDuration,
                            "plugin command ingress exceeds the supported time range",
                        )
                    })?;
                    self.append_ingress(
                        due_at,
                        descriptor.class,
                        priority,
                        IngressPayload::Plugin {
                            plugin: plugin.to_owned(),
                            packet_type,
                            payload,
                            affected_entities: affected,
                            archive_retention: Vec::new(),
                        },
                        Some(cause.clone()),
                        true,
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn index_current_domain_record_version(
    state: &mut RuntimeState,
    boundary: BoundaryId,
    change_index: u64,
    change: &DomainRecordChange,
) {
    // Records change only while their boundary settles, when `now` is that
    // boundary's committed time.
    let established_at = state.scheduler.now;
    // A version this change replaces stops being current. When its
    // establishing boundary is sealed, the live record is its only body, so
    // pin it before the record is replaced: a dependency declared on it,
    // now or while it was current, stays resolvable at the next seal and in
    // a continuation checkpoint, as in an unsealed run.
    if let Some(replaced) = state
        .metadata
        .current_domain_record_versions
        .get(&change.current.reference)
        && let super::DomainRecordVersionSource::BoundaryChange {
            boundary: sealed, ..
        } = replaced.version.established_by
        && sealed.get() <= state.evidence.archived.boundary_count
        && let Some(previous) = change
            .previous
            .as_ref()
            .filter(|previous| previous.version == replaced.version.version)
    {
        state
            .evidence
            .pinned
            .record_versions
            .insert(replaced.version.clone(), Arc::clone(previous));
    }
    let versions = &mut state.metadata.current_domain_record_versions;
    // An updated record keeps its shared key, so the persistent map copies no
    // key text along the path it changes.
    let key = versions
        .get_key_value(&change.current.reference)
        .map_or_else(
            || Arc::new(change.current.reference.clone()),
            |(key, _)| Arc::clone(key),
        );
    versions.insert(
        key,
        Arc::new(super::CurrentDomainRecordVersion {
            version: super::DomainRecordVersionRef {
                record: change.current.reference.clone(),
                version: change.current.version,
                established_by: super::DomainRecordVersionSource::BoundaryChange {
                    boundary,
                    change_index,
                },
            },
            established_at,
        }),
    );
}

/// Removes the markers a commit dropped from the store (a watermarked kind's
/// deleted records, `DomainRecordIdentityReuse::Watermarked`) from the
/// current-version index, after the commit's changes are indexed. As when a
/// change replaces a version, a dropped version whose establishing boundary
/// is sealed is pinned first, so it resolves as it does in an unsealed run
/// until the next seal or release rebuilds the closure.
pub(super) fn release_domain_record_markers(
    state: &mut RuntimeState,
    released: &[Arc<records::DomainRecord>],
) {
    for record in released {
        let Some(current) = state
            .metadata
            .current_domain_record_versions
            .get(&record.reference)
            .cloned()
        else {
            continue;
        };
        if current.version.version == record.version
            && let super::DomainRecordVersionSource::BoundaryChange {
                boundary: sealed, ..
            } = current.version.established_by
            && sealed.get() <= state.evidence.archived.boundary_count
        {
            state
                .evidence
                .pinned
                .record_versions
                .insert(current.version.clone(), Arc::clone(record));
        }
        state
            .metadata
            .current_domain_record_versions
            .remove(&record.reference);
    }
}

struct PendingReservationOffer {
    plugin: String,
    system: String,
    offer: ReservationOffer,
}

struct PendingReservationRequest {
    reservation: ReservationRef,
    request: ReservationRequest,
}

struct ReservationAllocationResult {
    by_reservation: BTreeMap<ReservationRef, ReservationAllocation>,
    offers: Vec<ReservationOfferRecord>,
    requests: Vec<ReservationRequestRecord>,
    records: Vec<ReservationAllocation>,
}

struct StagedBoundaryDirective {
    plugin: String,
    system: String,
    phase: BoundaryPhase,
    visibility: StateVisibility,
    directive: BoundaryDirective,
    /// What validation computed for a `PublishKnowledge` directive.
    knowledge: Option<ValidatedPublication>,
}

/// The boundary-wide state the knowledge stage of each phase extends.
struct KnowledgeStage<'a> {
    visible: &'a mut StagedKnowledgeEntries,
    /// The entries of `visible`, filed for an arrivals read.
    visible_arrivals: &'a mut StagedKnowledgeArrivals,
    pending: &'a mut Vec<BoundaryKnowledgeChange>,
    /// Aligned with `pending`: each change's body digests.
    digests: &'a mut Vec<Vec<KnowledgeBodyDigest>>,
    correlations: &'a mut BTreeSet<(String, String, String)>,
    next_locals: &'a mut BTreeMap<KnowledgeHolderRef, u64>,
}

/// What validating one system's proposal computed for its knowledge
/// publications: what they take from the boundary's budget, and per
/// publication the body digests and computed relation lists staging uses, so
/// that a body is encoded and its supersession resolved once.
#[derive(Default)]
struct ValidatedKnowledge {
    usage: KnowledgeBudgetUsage,
    publications: Vec<ValidatedPublication>,
}

struct ValidatedPublication {
    groups: Vec<ValidatedGroup>,
}

struct ValidatedGroup {
    /// Aligned with the group's drafts.
    digests: Vec<KnowledgeBodyDigest>,
    /// Under `CurrentOnSubjects`, by holder then draft: the IDs the entry
    /// supersedes. Empty under `Explicit`.
    computed: Vec<Vec<Vec<KnowledgeRecordId>>>,
}

/// Inserts committed knowledge changes into `ledger` and applies each
/// schema's retention, as a settling boundary commits them and as load
/// validation replays them. `digests` are aligned with `changes` and their
/// bodies.
pub(super) fn commit_knowledge_changes(
    ledger: &mut super::HolderLedgers,
    schemas: &super::knowledge::KnowledgeSchemas,
    changes: &[BoundaryKnowledgeChange],
    digests: &[Vec<KnowledgeBodyDigest>],
) -> Result<(), CanwuError> {
    let mut retiring = Vec::new();
    for (change, digests) in changes.iter().zip(digests) {
        if digests.len() != change.records.len() {
            return Err(CanwuError::new(
                ErrorCode::InvalidKnowledgeRecord,
                "knowledge publication digests do not match its bodies",
            ));
        }
        ledger
            .insert_publication(
                change.records.iter().cloned().zip(digests.iter().copied()),
                change
                    .holders
                    .iter()
                    .map(|publication| (&publication.holder, publication.entries.as_slice())),
            )
            .map_err(|error| {
                CanwuError::new(
                    ErrorCode::InvalidKnowledgeRecord,
                    format!("knowledge publication cannot be committed: {error:?}"),
                )
            })?;
        for publication in &change.holders {
            for entry in &publication.entries {
                let retires = !entry.supersedes.is_empty()
                    && change.body(entry.record).is_some_and(|body| {
                        schema_retention(schemas, &body.schema)
                            == KnowledgeRetention::RetireWhenSuperseded
                    });
                if retires {
                    retiring.push((&publication.holder, entry.record));
                }
            }
        }
    }
    retiring.sort_unstable();
    for (holder, id) in retiring {
        ledger.retire_superseded_by(holder, id);
    }
    Ok(())
}

/// The event one knowledge change emits.
pub(super) fn knowledge_published(
    change: &BoundaryKnowledgeChange,
) -> Result<KnowledgePublished, CanwuError> {
    let count = |count: usize| {
        u32::try_from(count).map_err(|_| {
            CanwuError::new(
                ErrorCode::KnowledgeLimitExceeded,
                "knowledge publication event count exceeds u32",
            )
        })
    };
    Ok(KnowledgePublished {
        holders: change
            .holders
            .iter()
            .map(|publication| publication.holder.clone())
            .collect(),
        record_count: count(change.records.len())?,
        entry_count: count(change.entry_count())?,
    })
}

/// The affected entities of a knowledge publication event: its holders.
pub(super) fn knowledge_published_affected(holders: &[KnowledgeHolderRef]) -> Vec<EntityRef> {
    holders
        .iter()
        .map(|holder| match holder {
            KnowledgeHolderRef::Person(person) => EntityRef::Person(*person),
            KnowledgeHolderRef::Entity(entity) => entity.clone(),
        })
        .collect()
}

#[derive(Default)]
struct PendingBoundaryEvidence {
    changes: Vec<BoundaryChange>,
    record_changes: Vec<DomainRecordChange>,
    /// Aligned with `record_changes`: the encodings the boundary hash commits
    /// to, as the record store computed them.
    record_change_encodings: Vec<records::RecordChangeEncodings>,
    emissions: Vec<BoundaryEmission>,
    generated_ingress: Vec<BoundaryIngressGeneration>,
    random_decisions: Vec<PendingRandomDecisionResolution>,
    person_availability_changes: Vec<super::BoundaryPersonAvailabilityChange>,
    created_persons: Vec<super::BoundaryPersonCreation>,
}

struct PendingRandomDecisionResolution {
    plugin: String,
    system: String,
    phase: BoundaryPhase,
    visibility: StateVisibility,
    resolution: super::RandomDecisionResolution,
}

fn proposal_evidence_refs(
    boundary: BoundaryId,
    pending: &PendingBoundaryEvidence,
) -> BTreeSet<EvidenceRef> {
    let mut values = BTreeSet::new();
    for (index, change) in pending.record_changes.iter().enumerate() {
        if let Ok(change_index) = u64::try_from(index) {
            values.insert(EvidenceRef::DomainRecordVersion(
                super::DomainRecordVersionRef {
                    record: change.current.reference.clone(),
                    version: change.current.version,
                    established_by: DomainRecordVersionSource::BoundaryChange {
                        boundary,
                        change_index,
                    },
                },
            ));
        }
    }
    values.extend(
        pending
            .emissions
            .iter()
            .map(|emission| EvidenceRef::Event(emission.event)),
    );
    values
}

pub(super) struct PendingBoundaryRandomDraw {
    pub(super) plugin: String,
    pub(super) system: String,
    pub(super) draw: random::PendingRandomDraw,
}

pub(super) struct CommittedBoundaryRandomDraw {
    pub(super) id: super::RandomDrawId,
    pub(super) stream: super::RandomStreamKey,
    pub(super) address: RandomDrawAddress,
}

/// Whether a boundary system is due in a boundary of `cadences` and
/// `calendar_marks`, in which `has_admitted_events` says whether
/// event-driven systems are due. A system with a calendar key is due only
/// when the boundary carries its own `(cadence, calendar)` mark; one without
/// a key whenever the boundary has its cadence, whichever calendars marked it.
pub(super) fn boundary_system_due(
    contract: &BoundarySystemContract,
    cadences: &[SystemCadence],
    calendar_marks: &[super::CalendarMark],
    has_admitted_events: bool,
) -> bool {
    match (&contract.cadence, &contract.calendar) {
        (SystemCadence::EventDriven, _) => has_admitted_events,
        (cadence, None) => cadences.contains(cadence),
        (cadence, Some(calendar)) => calendar_marks
            .iter()
            .any(|mark| mark.cadence == *cadence && mark.calendar == *calendar),
    }
}

/// Whether a boundary system was due in the settled boundary `record`.
pub(super) fn boundary_record_system_due(
    contract: &BoundarySystemContract,
    record: &BoundaryRecord,
) -> bool {
    boundary_system_due(
        contract,
        &record.cadences,
        &record.calendar_marks,
        boundary_has_event_ingress(record),
    )
}

pub(super) fn boundary_has_event_ingress(record: &BoundaryRecord) -> bool {
    !record.admitted_events.is_empty() || !record.admitted_ingress.is_empty()
}

#[allow(clippy::too_many_arguments)]
fn validate_boundary_proposal(
    plugin: &str,
    contract: &BoundarySystemContract,
    current: &RuntimeCurrentState,
    committed_availability: &PersistentOrdMap<super::PersonId, super::PersonAvailability>,
    now: SimTime,
    runtime: &RuntimeState,
    boundary_id: BoundaryId,
    pending_evidence: &PendingBoundaryEvidence,
    plugins: &PluginRegistry,
    record_overlay: &records::DomainRecordOverlay,
    knowledge_overlay: &StagedKnowledgeEntries,
    proposal: &BoundaryProposal,
    pending_random_draws: &[random::PendingRandomDraw],
) -> Result<ValidatedKnowledge, CanwuError> {
    if contract.phase != BoundaryPhase::ReservationAndAllocation
        && (!proposal.offers.is_empty() || !proposal.requests.is_empty())
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidBoundary,
            format!(
                "boundary system {plugin}.{} proposed reservations in phase {:?}",
                contract.name, contract.phase
            ),
        ));
    }

    let entity_exists = |entity: &EntityRef| {
        proposal_entity_exists(
            current,
            &plugins.record_schemas,
            record_overlay,
            proposal,
            entity,
        )
    };
    let mut offered_pools = BTreeSet::new();
    for offer in &proposal.offers {
        validate_reservation_pool(&offer.pool, &entity_exists)?;
        if !contract.reservation_offers.contains(&offer.pool.state)
            || plugins
                .state_owners
                .get(&offer.pool.state)
                .is_none_or(|owner| owner != plugin)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!(
                    "boundary system {plugin}.{} offered undeclared state {}.{}",
                    contract.name, offer.pool.state.namespace, offer.pool.state.name
                ),
            ));
        }
        if !offered_pools.insert(&offer.pool) {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!(
                    "boundary system {plugin}.{} offered the same reservation pool twice",
                    contract.name
                ),
            ));
        }
    }

    let mut request_names = BTreeSet::new();
    for request in &proposal.requests {
        validate_reservation_pool(&request.pool, &entity_exists)?;
        if request.request.trim().is_empty()
            || request.request != request.request.trim()
            || request.tie_break.trim().is_empty()
            || request.tie_break != request.tie_break.trim()
            || request.quantity == 0
            || !request_names.insert(&request.request)
            || !contract.reservation_requests.contains(&request.pool.state)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!(
                    "boundary system {plugin}.{} produced an invalid reservation request",
                    contract.name
                ),
            ));
        }
    }

    let mut validated_knowledge = ValidatedKnowledge::default();
    let mut component_keys = BTreeSet::new();
    let mut record_targets = BTreeSet::new();
    let mut producer_correlations = BTreeSet::new();
    let mut published_entries = BTreeSet::new();
    let mut random_decision_samples = BTreeSet::new();
    let mut cancelled_ingress = BTreeSet::new();
    for directive in &proposal.directives {
        match directive {
            BoundaryDirective::SetComponent {
                state: state_key,
                entity,
                component,
                ..
            } => {
                if component.trim().is_empty()
                    || component != component.trim()
                    || !contract.writes.contains(state_key)
                    || plugins
                        .state_owners
                        .get(state_key)
                        .is_none_or(|owner| owner != plugin)
                    || is_domain_record_state(&plugins.record_schemas, state_key)
                {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        format!(
                            "boundary system {plugin}.{} produced an undeclared component write",
                            contract.name
                        ),
                    ));
                }
                if !entity_exists(entity) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!(
                            "boundary system {plugin}.{} targeted missing entity {entity}",
                            contract.name
                        ),
                    )
                    .with_entity(entity.clone()));
                }
                let key = component_key(plugin, state_key, entity, component);
                if !component_keys.insert(key) {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        format!(
                            "boundary system {plugin}.{} wrote the same component twice",
                            contract.name
                        ),
                    ));
                }
            }
            BoundaryDirective::MutateRecord { mutation, summary } => {
                let target = mutation.target();
                let state_key = records::record_state_key(&target.kind);
                if !canonical_text(summary)
                    || !contract.writes.contains(&state_key)
                    || plugins
                        .state_owners
                        .get(&state_key)
                        .is_none_or(|owner| owner != plugin)
                    || plugins
                        .record_schemas
                        .get(&target.kind)
                        .is_none_or(|(owner, _)| owner != plugin)
                {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        format!(
                            "boundary system {plugin}.{} produced an undeclared record mutation",
                            contract.name
                        ),
                    ));
                }
                // A watermarked kind's creates come only from the systems
                // that declare them, so registration can keep them in one
                // write stage (G-137).
                if matches!(mutation, records::DomainRecordMutation::Create { .. })
                    && !contract.creates.contains(&state_key)
                    && records::kind_is_watermarked(&plugins.record_schemas, &target.kind)
                {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        format!(
                            "boundary system {plugin}.{} created a watermarked {} record without declaring its creates",
                            contract.name, target.kind
                        ),
                    ));
                }
                if !record_targets.insert(target.clone()) {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        format!(
                            "boundary system {plugin}.{} mutated the same record twice",
                            contract.name
                        ),
                    ));
                }
            }
            BoundaryDirective::Emit {
                event_type,
                affected,
                ..
            } => {
                if event_type.trim().is_empty()
                    || event_type != event_type.trim()
                    || !contract.emits.contains(event_type)
                {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidBoundary,
                        format!(
                            "boundary system {plugin}.{} emitted an undeclared event type",
                            contract.name
                        ),
                    ));
                }
                if affected.iter().any(|entity| !entity_exists(entity)) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!(
                            "boundary system {plugin}.{} emitted an event for a missing entity",
                            contract.name
                        ),
                    ));
                }
            }
            BoundaryDirective::PublishKnowledge {
                visibility,
                producer_correlation,
                supersession,
                groups,
                summary,
            } => {
                if !canonical_text(summary)
                    || summary.len() > crate::KnowledgeLimitsV1::CURRENT.text_bytes
                {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidKnowledgeRecord,
                        "knowledge publication summary is not canonical or exceeds its limit",
                    ));
                }
                if let Some(value) = producer_correlation
                    && (!canonical_text(value)
                        || value.len() > 256
                        || !producer_correlations.insert(value))
                {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidKnowledgeRecord,
                        "producer correlation is invalid or duplicated",
                    ));
                }
                let publication = validate_knowledge_publication(
                    &KnowledgePublicationContext {
                        plugin,
                        contract,
                        current,
                        runtime,
                        boundary_id,
                        pending_evidence,
                        plugins,
                        knowledge_overlay,
                        learned_at: now,
                    },
                    *visibility,
                    *supersession,
                    groups,
                    &mut published_entries,
                    &mut validated_knowledge.usage,
                )?;
                validated_knowledge.publications.push(publication);
            }
            BoundaryDirective::ScheduleIngress {
                after,
                packet_type,
                payload,
                affected,
                ..
            } => {
                let descriptor = plugins
                    .ingress
                    .get(&(plugin.to_owned(), packet_type.clone()))
                    .ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidPayload,
                            format!(
                                "boundary system {plugin}.{} scheduled undeclared ingress type {packet_type}",
                                contract.name
                            ),
                        )
                    })?;
                if after.is_negative() || now.checked_add(*after).is_none() {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidDuration,
                        "boundary-generated ingress requires a nonnegative supported delay",
                    ));
                }
                descriptor.payload_schema.validate(payload)?;
                if affected.iter().any(|entity| {
                    !proposal_entity_identity_exists(
                        current,
                        &plugins.record_schemas,
                        proposal,
                        entity,
                    )
                }) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!(
                            "boundary system {plugin}.{} scheduled ingress for an unknown entity identity",
                            contract.name
                        ),
                    ));
                }
            }
            BoundaryDirective::SchedulePluginIngress {
                target_plugin,
                after,
                packet_type,
                payload,
                affected,
                ..
            } => {
                let grant = super::PluginIngressTarget {
                    target_plugin: target_plugin.clone(),
                    packet_type: packet_type.clone(),
                };
                if !contract.plugin_ingress_targets.contains(&grant) {
                    return Err(CanwuError::new(
                        ErrorCode::UndeclaredStateWrite,
                        format!(
                            "boundary system {plugin}.{} did not declare target ingress {target_plugin}.{packet_type}",
                            contract.name
                        ),
                    ));
                }
                let descriptor = plugins
                    .ingress
                    .get(&(target_plugin.clone(), packet_type.clone()))
                    .ok_or_else(|| {
                        CanwuError::new(
                            ErrorCode::InvalidPayload,
                            format!(
                                "boundary system {plugin}.{} scheduled undeclared target ingress {target_plugin}.{packet_type}",
                                contract.name
                            ),
                        )
                    })?;
                if after.is_negative() || now.checked_add(*after).is_none() {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidDuration,
                        "boundary-generated cross-plugin ingress requires a nonnegative supported delay",
                    ));
                }
                descriptor.payload_schema.validate(payload)?;
                if affected.iter().any(|entity| {
                    !proposal_entity_identity_exists(
                        current,
                        &plugins.record_schemas,
                        proposal,
                        entity,
                    )
                }) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!(
                            "boundary system {plugin}.{} scheduled cross-plugin ingress for an unknown entity identity",
                            contract.name
                        ),
                    ));
                }
            }
            BoundaryDirective::CancelPluginIngress { ingress_id, reason } => {
                if !valid_ingress_cancellation_reason(reason)
                    || !cancelled_ingress.insert(*ingress_id)
                {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidPayload,
                        format!(
                            "boundary system {plugin}.{} proposed a duplicate or malformed ingress cancellation",
                            contract.name
                        ),
                    ));
                }
            }
            BoundaryDirective::ResolveDecisionRandomly { resolution } => {
                validate_random_decision_resolution(
                    plugin,
                    contract,
                    current,
                    committed_availability,
                    pending_random_draws,
                    &mut random_decision_samples,
                    resolution,
                )?;
            }
            BoundaryDirective::SetPersonAvailability {
                person,
                availability,
                summary,
            } => {
                super::persons::validate_availability_directive(
                    plugin,
                    contract,
                    now,
                    *person,
                    availability,
                    summary,
                    &entity_exists,
                )?;
            }
            BoundaryDirective::RecordEvaluationTrace { trace } => {
                super::evaluation::validate_trace_shape(
                    contract.phase,
                    trace,
                    boundary_id,
                    runtime.metadata.run_configuration.evaluation_limits(),
                )?;
                if !proposal_entity_identity_exists(
                    current,
                    &plugins.record_schemas,
                    proposal,
                    &trace.subject,
                ) {
                    return Err(CanwuError::new(
                        ErrorCode::EntityNotFound,
                        format!(
                            "boundary system {plugin}.{} traced an evaluation of unknown subject {}",
                            contract.name, trace.subject
                        ),
                    )
                    .with_entity(trace.subject.clone()));
                }
                for reference in trace.terms.iter().flat_map(|term| &term.evidence) {
                    validate_proposal_evidence_reference(
                        runtime,
                        boundary_id,
                        pending_evidence,
                        reference,
                    )?;
                }
            }
            BoundaryDirective::CreatePerson {
                draft,
                correlation,
                summary,
            } => {
                super::persons::validate_person_draft(
                    &super::persons::PersonDraftContext {
                        plugin,
                        contract,
                        now,
                        government_exists: &|id| current.governments.contains_key(&id),
                        territory_exists: &|id| current.territories.contains_key(&id),
                        entity_exists: &entity_exists,
                    },
                    draft,
                    correlation,
                    summary,
                )?;
                validate_proposal_evidence_reference(
                    runtime,
                    boundary_id,
                    pending_evidence,
                    &draft.provenance,
                )?;
            }
            BoundaryDirective::RegisterTransitionManifest { .. }
            | BoundaryDirective::StageTransitionWrite { .. } => {
                return Err(transition_directive_not_admitted(plugin, &contract.name));
            }
        }
    }
    Ok(validated_knowledge)
}

/// What validating one knowledge publication reads.
struct KnowledgePublicationContext<'a> {
    plugin: &'a str,
    contract: &'a BoundarySystemContract,
    current: &'a RuntimeCurrentState,
    runtime: &'a RuntimeState,
    boundary_id: BoundaryId,
    pending_evidence: &'a PendingBoundaryEvidence,
    plugins: &'a PluginRegistry,
    knowledge_overlay: &'a StagedKnowledgeEntries,
    learned_at: SimTime,
}

/// Validates one `PublishKnowledge` directive at the publisher's cut and
/// adds what it takes to `usage`.
///
/// Per directive: the phase, the per-directive bounds, sorted unique holders
/// per group, and one holder per group under `Explicit`. Per group holder:
/// eligibility. Per draft, once whatever the number of holders: the grant and
/// schema, one canonical encoding giving the body digest and the payload
/// bytes the budget charges, the body's shape, the relation lists, and the
/// origin evidence. Per holder and draft: the relation rule under
/// `Explicit`, or the computed list under `CurrentOnSubjects`, and the
/// duplicate check, which keeps a digest per entry instead of its bytes.
fn validate_knowledge_publication<'p>(
    context: &KnowledgePublicationContext<'_>,
    visibility: StateVisibility,
    supersession: KnowledgeSupersession,
    groups: &'p [super::KnowledgePublicationGroup],
    published_entries: &mut BTreeSet<(&'p KnowledgeHolderRef, [u8; 32])>,
    usage: &mut KnowledgeBudgetUsage,
) -> Result<ValidatedPublication, CanwuError> {
    let limits = crate::KnowledgeLimitsV1::CURRENT;
    if !matches!(
        context.contract.phase,
        BoundaryPhase::PerceptionAndAttentionRefresh
            | BoundaryPhase::PerspectiveAndReportMaterialization
    ) {
        return Err(CanwuError::new(
            ErrorCode::UndeclaredKnowledgeWrite,
            "knowledge publication is allowed only in phases 4 and 13",
        ));
    }
    let bodies = groups
        .iter()
        .map(|group| group.records.len())
        .fold(0_usize, usize::saturating_add);
    let entries = groups
        .iter()
        .map(|group| group.holders.len().saturating_mul(group.records.len()))
        .fold(0_usize, usize::saturating_add);
    if groups.is_empty()
        || groups
            .iter()
            .any(|group| group.holders.is_empty() || group.records.is_empty())
        || bodies > limits.records_per_batch
        || entries > limits.holder_entries_per_batch
    {
        return Err(CanwuError::new(
            ErrorCode::KnowledgeLimitExceeded,
            "knowledge publication has an empty group or exceeds its per-directive record or entry bound",
        ));
    }
    let current = context.current;
    let record_schemas = &context.plugins.record_schemas;
    let committed = &current.knowledge.records;
    let mut validated = Vec::with_capacity(groups.len());
    for group in groups {
        if group.holders.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(CanwuError::new(
                ErrorCode::InvalidKnowledgeRecord,
                "knowledge publication group holders must be sorted and unique",
            ));
        }
        if supersession == KnowledgeSupersession::Explicit && group.holders.len() != 1 {
            return Err(CanwuError::new(
                ErrorCode::InvalidKnowledgeRecord,
                "an Explicit knowledge publication group must have exactly one holder",
            ));
        }
        for holder in &group.holders {
            super::knowledge::validate_holder_for_publication(holder, current, record_schemas)?;
        }
        let mut digests = Vec::with_capacity(group.records.len());
        for draft in &group.records {
            let Some(grant) = context
                .contract
                .knowledge_writes
                .iter()
                .find(|grant| grant.schema == draft.schema)
            else {
                return Err(CanwuError::new(
                    ErrorCode::UndeclaredKnowledgeWrite,
                    format!(
                        "boundary system {}.{} did not declare the knowledge schema",
                        context.plugin, context.contract.name
                    ),
                ));
            };
            if !grant.visibilities.contains(&visibility) {
                return Err(CanwuError::new(
                    ErrorCode::UndeclaredKnowledgeWrite,
                    "knowledge publication visibility is not granted",
                ));
            }
            let Some((owner, schema)) = context.plugins.knowledge_schemas.get(&draft.schema) else {
                return Err(CanwuError::new(
                    ErrorCode::InvalidKnowledgeSchema,
                    "knowledge publication uses an unregistered schema",
                ));
            };
            if owner != context.plugin || !schema.writable {
                return Err(CanwuError::new(
                    ErrorCode::UndeclaredKnowledgeWrite,
                    "knowledge publication uses a foreign or read-only schema",
                ));
            }
            let (digest, payload_bytes) = KnowledgeBodyDigest::of_draft(draft, context.learned_at)?;
            super::knowledge::validate_body_shape(
                &BodyShape::of_draft(draft),
                payload_bytes,
                schema,
                current,
                record_schemas,
                true,
            )?;
            super::knowledge::validate_relation_lists(&draft.supersedes, &draft.contradicts)?;
            for reference in &draft.origin.evidence {
                validate_proposal_evidence_reference(
                    context.runtime,
                    context.boundary_id,
                    context.pending_evidence,
                    reference,
                )?;
            }
            match supersession {
                KnowledgeSupersession::Explicit => {
                    // Load validation applies the same rule to the same two
                    // sets, so a load accepts exactly what is admitted here.
                    super::knowledge::validate_relation_targets(
                        &group.holders[0],
                        &draft.schema.kind,
                        draft.supersedes.iter().chain(&draft.contradicts),
                        committed,
                        context.knowledge_overlay,
                    )
                    .map_err(knowledge_relation_error)?;
                }
                KnowledgeSupersession::CurrentOnSubjects => {
                    if !draft.supersedes.is_empty() || !draft.contradicts.is_empty() {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidKnowledgeRecord,
                            "a CurrentOnSubjects knowledge draft must not name relations",
                        ));
                    }
                }
            }
            usage.payload_bytes = usage.payload_bytes.saturating_add(payload_bytes);
            digests.push(digest);
        }
        let mut computed = Vec::new();
        if supersession == KnowledgeSupersession::CurrentOnSubjects {
            for holder in &group.holders {
                let mut lists = Vec::with_capacity(group.records.len());
                for draft in &group.records {
                    let heads = super::knowledge::current_heads_at_cut(
                        holder,
                        &draft.schema.kind,
                        &draft.subjects,
                        committed,
                        Some(context.knowledge_overlay),
                        limits.relations_per_record,
                    );
                    if heads.truncated {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidKnowledgeRecord,
                            "a CurrentOnSubjects knowledge draft matches more current records than one record may supersede",
                        ));
                    }
                    lists.push(heads.records);
                }
                computed.push(lists);
            }
        }
        for holder in &group.holders {
            for (draft, digest) in group.records.iter().zip(&digests) {
                if !published_entries.insert((holder, entry_key(digest, draft))) {
                    return Err(CanwuError::new(
                        ErrorCode::InvalidKnowledgeRecord,
                        "one system proposal publishes the same knowledge draft to one holder twice",
                    ));
                }
            }
        }
        validated.push(ValidatedGroup { digests, computed });
    }
    usage.records = usage.records.saturating_add(bodies);
    usage.entries = usage.entries.saturating_add(entries);
    Ok(ValidatedPublication { groups: validated })
}

/// The duplicate-check key of a draft published to one holder: its body
/// digest and its relation lists.
fn entry_key(
    digest: &KnowledgeBodyDigest,
    draft: &canwu_knowledge::KnowledgeRecordDraft,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"canwu.knowledge.proposal-entry.v1");
    hasher.update(&[0]);
    hasher.update(digest.as_bytes());
    for list in [&draft.supersedes, &draft.contradicts] {
        hasher.update(&(list.len() as u64).to_le_bytes());
        for id in list {
            hasher.update(&id.get().to_le_bytes());
        }
    }
    *hasher.finalize().as_bytes()
}

fn knowledge_relation_error(error: super::knowledge::KnowledgeRelationError) -> CanwuError {
    match error {
        super::knowledge::KnowledgeRelationError::Unresolved => CanwuError::new(
            ErrorCode::KnowledgeRecordNotFound,
            "knowledge relation does not resolve for the same holder at this cut",
        ),
        super::knowledge::KnowledgeRelationError::CrossKind => CanwuError::new(
            ErrorCode::InvalidKnowledgeRecord,
            "knowledge supersession and contradiction cannot cross schema kinds",
        ),
    }
}

/// A publication reaches staging with its validation, group by group and
/// draft by draft; any other shape is a kernel fault.
fn knowledge_stage_misaligned() -> CanwuError {
    CanwuError::new(
        ErrorCode::InvalidBoundary,
        "knowledge stage received a publication whose validation does not match it",
    )
}

/// Transition directives are resolved by the boundary transition ledger
/// before proposal validation, so reaching one later is a kernel fault.
fn transition_directive_not_admitted(plugin: &str, system: &str) -> CanwuError {
    CanwuError::new(
        ErrorCode::InvalidBoundary,
        format!(
            "boundary system {plugin}.{system} produced a transition directive outside the transition ledger"
        ),
    )
}

/// Validates one `ResolveDecisionRandomly` directive before its draw is
/// committed.
///
/// Availability is read from `committed_availability`, the state committed
/// before this boundary began: a resolution whose ticket has an unavailable
/// person decision maker (`DecisionMakerUnavailable`) or an assigned
/// controller with an unavailable authority person (`IssuerUnavailable`)
/// fails the boundary. The sweep and `Open` admission normally keep such
/// tickets closed, so this is a safeguard. Changes made in the same boundary
/// are deliberately not consulted; failing here would roll back that change
/// with the rest of the boundary and repeat on every retry. Such a draw is
/// committed and the end-of-boundary sweep then cancels the ticket, so the
/// generated resolution is rejected at its admission.
fn validate_random_decision_resolution(
    plugin: &str,
    contract: &BoundarySystemContract,
    current: &RuntimeCurrentState,
    committed_availability: &PersistentOrdMap<super::PersonId, super::PersonAvailability>,
    pending_random_draws: &[random::PendingRandomDraw],
    used_samples: &mut BTreeSet<(super::RandomStreamKey, RandomDrawAddress)>,
    resolution: &super::RandomDecisionResolution,
) -> Result<(), CanwuError> {
    if resolution.decision_request_id.get() == 0
        || resolution
            .command_request_id
            .is_some_and(|request_id| request_id.get() == 0)
        || resolution.expected_version == 0
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "random decision resolution requires nonzero request IDs and ticket version",
        ));
    }
    let ticket = current
        .decisions
        .ticket(resolution.ticket_id)
        .ok_or_else(|| {
            CanwuError::new(
                ErrorCode::InvalidDecision,
                "random decision resolution references an unknown ticket",
            )
        })?;
    if !ticket.is_open()
        || ticket.version != resolution.expected_version
        || ticket.assigned_controller != resolution.controller_id
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "random decision resolution references a closed, stale, or differently controlled ticket",
        ));
    }
    let controller = current
        .decisions
        .controller(&resolution.controller_id)
        .ok_or_else(|| {
            CanwuError::new(
                ErrorCode::InvalidDecision,
                "random decision resolution references an unknown controller",
            )
        })?;
    super::persons::validate_decision_preparation(committed_availability, ticket, controller)?;
    match &resolution.tie_break {
        None if controller.policy.kind != DecisionPolicyKind::Random => {
            return Err(CanwuError::new(
                ErrorCode::InvalidDecision,
                "random decision resolution requires a controller with random policy identity",
            ));
        }
        None => {}
        Some(pending) => validate_random_tie_break(controller, ticket, resolution, pending)?,
    }
    if !contract.random_streams.contains(&resolution.sample.stream) {
        return Err(CanwuError::new(
            ErrorCode::UndeclaredRandomStream,
            format!(
                "boundary system {plugin}.{} did not declare the random decision stream",
                contract.name
            ),
        ));
    }
    let RandomDrawAddress::OperationV1(address) = &resolution.sample.address else {
        return Err(CanwuError::new(
            ErrorCode::InvalidRandomDraw,
            "random decisions require an operation-keyed draw",
        ));
    };
    if address.producer_plugin != plugin
        || address.target
            != (RandomOperationTarget::DecisionTicket {
                ticket_id: ticket.id,
                ticket_version: ticket.version,
            })
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidRandomDraw,
            "random decision draw address does not bind the current ticket version",
        ));
    }
    let sample_key = (
        resolution.sample.stream.clone(),
        resolution.sample.address.clone(),
    );
    if !used_samples.insert(sample_key.clone()) {
        return Err(CanwuError::new(
            ErrorCode::InvalidRandomDraw,
            "one random draw cannot resolve more than one decision",
        ));
    }
    if !pending_random_draws.iter().any(|draw| {
        draw.stream == sample_key.0
            && draw.address == sample_key.1
            && draw.upper_exclusive == resolution.sample.upper_exclusive
            && draw.value == resolution.sample.value
    }) {
        return Err(CanwuError::new(
            ErrorCode::InvalidRandomDraw,
            "random decision resolution does not reference a draw produced by this proposal",
        ));
    }
    let total_weight = resolution
        .option_weights
        .iter()
        .try_fold(0_u64, |total, option| total.checked_add(option.weight))
        .ok_or_else(|| {
            CanwuError::new(
                ErrorCode::InvalidDecision,
                "random decision option weights overflow the supported range",
            )
        })?;
    if total_weight != resolution.sample.upper_exclusive {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "random decision option weights disagree with the draw bound",
        ));
    }
    let selected = random_resolution_selection(ticket, resolution)?;
    let action = &ticket
        .option(&selected)
        .expect("validated random decision selected an existing option")
        .action;
    if matches!(action, DecisionAction::Command { .. }) != resolution.command_request_id.is_some() {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "random decision command options require exactly one command request ID",
        ));
    }
    Ok(())
}

/// Validates the pending utility-policy decision a random tie-break resolves:
/// the draw covers exactly its near-equivalent candidates, and the generated
/// resolution can carry its evaluations and fired guards unchanged.
fn validate_random_tie_break(
    controller: &super::DecisionControllerBinding,
    ticket: &super::DecisionTicket,
    resolution: &super::RandomDecisionResolution,
    pending: &PolicyDecision,
) -> Result<(), CanwuError> {
    if controller.policy.kind != DecisionPolicyKind::Utility || !controller.random_tie_break {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "a random tie-break requires a utility-policy controller that permits tie-breaks",
        ));
    }
    let DecisionOutcome::PendingRandom { candidates } = &pending.outcome else {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "a random tie-break must carry a pending random policy decision",
        ));
    };
    if candidates != &resolution.option_weights
        || !pending.is_random_tie_break()
        || pending.external.is_some()
        || pending.random.is_some()
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidDecision,
            "random tie-break weights must equal the pending candidates of an evidence-free random stage",
        ));
    }
    pending
        .validate(ticket)
        .map_err(|error| CanwuError::new(ErrorCode::InvalidDecision, error.to_string()))
}

/// Selects the option a random decision resolution draws: every available
/// option for a random-policy controller, only the pending candidates for a
/// utility-policy tie-break.
pub(super) fn random_resolution_selection(
    ticket: &super::DecisionTicket,
    resolution: &super::RandomDecisionResolution,
) -> Result<String, CanwuError> {
    if resolution.tie_break.is_some() {
        DecisionRandomEvidence::selected_candidate(
            ticket,
            &resolution.option_weights,
            resolution.sample.value,
        )
    } else {
        DecisionRandomEvidence::selected_option(
            ticket,
            &resolution.option_weights,
            resolution.sample.value,
        )
    }
    .map_err(|error| CanwuError::new(ErrorCode::InvalidDecision, error.to_string()))
}

pub(super) fn random_policy_summary(option_id: &str) -> String {
    format!("random policy selected {option_id}")
}

pub(super) fn random_tie_break_summary(option_id: &str) -> String {
    format!("random tie-break selected {option_id}")
}

fn validate_proposal_evidence_reference(
    runtime: &RuntimeState,
    boundary_id: BoundaryId,
    pending: &PendingBoundaryEvidence,
    reference: &EvidenceRef,
) -> Result<(), CanwuError> {
    if let EvidenceRef::DomainRecordVersion(version) = reference
        && let DomainRecordVersionSource::BoundaryChange {
            boundary,
            change_index,
        } = version.established_by
        && boundary == boundary_id
    {
        let resolved = usize::try_from(change_index)
            .ok()
            .and_then(|index| pending.record_changes.get(index))
            .is_some_and(|change| {
                change.current.reference == version.record
                    && change.current.version == version.version
            });
        return if resolved {
            Ok(())
        } else {
            Err(CanwuError::new(
                ErrorCode::EvidenceUnavailable,
                "knowledge origin references an unavailable current-boundary record version",
            ))
        };
    }

    if let EvidenceRef::Event(id) = reference
        && runtime
            .evidence
            .retained_event(*id)
            .is_some_and(|event| event.cause == Some(CauseRef::Boundary(boundary_id)))
    {
        if pending
            .emissions
            .iter()
            .any(|emission| emission.event == *id)
        {
            return Ok(());
        }
        return Err(CanwuError::new(
            ErrorCode::EvidenceUnavailable,
            "knowledge origin references an event outside the proposal-visible boundary cut",
        ));
    }

    if let EvidenceRef::Ingress(id) = reference
        && runtime
            .evidence
            .retained_ingress(*id)
            .is_some_and(|record| record.cause == Some(CauseRef::Boundary(boundary_id)))
    {
        return Err(CanwuError::new(
            ErrorCode::EvidenceUnavailable,
            "current-boundary generated ingress is not proposal-visible evidence",
        ));
    }

    match resolve_evidence_reference(&RuntimeValidationContext::new(runtime), reference) {
        EvidenceAvailability::Retained | EvidenceAvailability::Archived => Ok(()),
        EvidenceAvailability::Missing => Err(CanwuError::new(
            ErrorCode::EvidenceUnavailable,
            "knowledge origin references missing or wrong-version evidence",
        )),
    }
}

fn validate_reservation_pool(
    pool: &ReservationPoolKey,
    entity_exists: &dyn Fn(&EntityRef) -> bool,
) -> Result<(), CanwuError> {
    if pool.resource.trim().is_empty()
        || pool.resource != pool.resource.trim()
        || !entity_exists(&pool.entity)
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidBoundary,
            "reservation pools require a canonical resource and an existing entity",
        ));
    }
    Ok(())
}

fn extend_boundary_overlay(
    current: &RuntimeCurrentState,
    record_overlay: &records::DomainRecordOverlay,
    overlay: &mut BTreeMap<PluginComponentKey, PluginComponentRecord>,
    directives: &[StagedBoundaryDirective],
) -> Result<(), CanwuError> {
    extend_boundary_component_overlay(current, record_overlay, overlay, directives, false)
}

fn extend_boundary_candidate_overlay(
    current: &RuntimeCurrentState,
    record_overlay: &records::DomainRecordOverlay,
    overlay: &mut BTreeMap<PluginComponentKey, PluginComponentRecord>,
    directives: &[StagedBoundaryDirective],
) -> Result<(), CanwuError> {
    extend_boundary_component_overlay(current, record_overlay, overlay, directives, true)
}

fn extend_boundary_component_overlay(
    current: &RuntimeCurrentState,
    record_overlay: &records::DomainRecordOverlay,
    overlay: &mut BTreeMap<PluginComponentKey, PluginComponentRecord>,
    directives: &[StagedBoundaryDirective],
    include_next_boundary: bool,
) -> Result<(), CanwuError> {
    for staged in directives.iter().filter(|staged| {
        include_next_boundary || staged.visibility == StateVisibility::SameBoundary
    }) {
        if let BoundaryDirective::SetComponent {
            state: state_key,
            entity,
            component,
            value,
            ..
        } = &staged.directive
        {
            let key = component_key(&staged.plugin, state_key, entity, component);
            if overlay.contains_key(&key) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidBoundary,
                    "multiple boundary proposals target the same component",
                ));
            }
            if !runtime_entity_exists_with_record_overlay(current, record_overlay, entity) {
                return Err(CanwuError::new(
                    ErrorCode::EntityNotFound,
                    format!("boundary proposal targeted missing entity {entity}"),
                ));
            }
            overlay.insert(
                key,
                PluginComponentRecord {
                    plugin: staged.plugin.clone(),
                    state: state_key.clone(),
                    entity: entity.clone(),
                    component: component.clone(),
                    value: value.clone(),
                },
            );
        }
    }
    Ok(())
}

fn extend_boundary_record_overlay(
    context: &BoundaryRecordOverlayContext<'_>,
    overlay: &mut records::DomainRecordOverlay,
    directives: &[StagedBoundaryDirective],
) -> Result<Option<PreparedRecordStage>, CanwuError> {
    extend_boundary_domain_record_overlay(context, overlay, directives, false)
}

fn extend_boundary_record_candidate_overlay(
    context: &BoundaryRecordOverlayContext<'_>,
    overlay: &mut records::DomainRecordOverlay,
    directives: &[StagedBoundaryDirective],
) -> Result<(), CanwuError> {
    extend_boundary_domain_record_overlay(context, overlay, directives, true).map(|_| ())
}

/// Whether a phase's record writes are all same-boundary writes, so its
/// candidate overlay (every write) and visible overlay (same-boundary writes)
/// apply the same requests.
fn record_writes_are_same_boundary(directives: &[StagedBoundaryDirective]) -> bool {
    directives.iter().all(|staged| {
        staged.visibility == StateVisibility::SameBoundary
            || !matches!(staged.directive, BoundaryDirective::MutateRecord { .. })
    })
}

struct BoundaryRecordOverlayContext<'a> {
    current: &'a RuntimeCurrentState,
    now: SimTime,
    scheduled_actions: &'a PersistentOrdMap<ScheduleKey, Arc<ScheduledAction>>,
    run_configuration: &'a RunConfigurationSnapshot,
    schemas: &'a records::DomainRecordSchemas,
}

/// One stage's record mutations applied to the committed store while the
/// stage's visible overlay was built.
///
/// The commit of the same stage applies the same requests to the store, so
/// when the store still has the roots the preparation started from, the
/// commit takes this result instead of applying, validating, and hashing
/// every write a second time. Applying a bundle is a pure function of the
/// store and the requests, so the reuse cannot change the outcome; a debug
/// build recomputes the commit and asserts that it does not.
pub(super) struct PreparedRecordStage {
    base_roots: records::DomainRecordCommitmentRoots,
    applied: records::AppliedRecordBundle,
    /// Whether the preparation moved the drafts' payloads out of their
    /// directives, so that the commit cannot apply them again.
    payloads_taken: bool,
    /// Copies of the moved payloads, which a debug build uses to recompute
    /// the commit.
    #[cfg(debug_assertions)]
    taken_payloads: BTreeMap<super::DomainRecordRef, Value>,
}

impl PreparedRecordStage {
    /// Whether this preparation applied exactly `requests` to a store with
    /// `current`'s roots.
    fn prepared_for(
        &self,
        current: &records::PersistentDomainRecordStore,
        requests: &[records::DomainMutationRequest<'_>],
    ) -> bool {
        if current.roots() != &self.base_roots || requests.len() != self.applied.changes.len() {
            return false;
        }
        let mut requests = requests.iter().collect::<Vec<_>>();
        requests.sort_by(|left, right| left.mutation.target().cmp(right.mutation.target()));
        requests
            .iter()
            .zip(&self.applied.changes)
            .all(|(request, change)| {
                request.mutation.target() == &change.current.reference
                    && request.plugin == change.plugin
                    && request.system == change.system
                    && request.summary == change.summary
                    && request.visibility == change.visibility
            })
    }
}

fn record_mutation_request(
    staged: &StagedBoundaryDirective,
    payload: Option<Value>,
) -> Option<records::DomainMutationRequest<'_>> {
    match &staged.directive {
        BoundaryDirective::MutateRecord { mutation, summary } => {
            Some(records::DomainMutationRequest {
                payload,
                plugin: &staged.plugin,
                system: &staged.system,
                visibility: staged.visibility,
                mutation,
                summary,
            })
        }
        BoundaryDirective::SetComponent { .. }
        | BoundaryDirective::Emit { .. }
        | BoundaryDirective::ScheduleIngress { .. }
        | BoundaryDirective::SchedulePluginIngress { .. }
        | BoundaryDirective::ResolveDecisionRandomly { .. }
        | BoundaryDirective::PublishKnowledge { .. }
        | BoundaryDirective::SetPersonAvailability { .. }
        | BoundaryDirective::CreatePerson { .. }
        | BoundaryDirective::CancelPluginIngress { .. }
        | BoundaryDirective::RecordEvaluationTrace { .. }
        | BoundaryDirective::RegisterTransitionManifest { .. }
        | BoundaryDirective::StageTransitionWrite { .. } => None,
    }
}

fn extend_boundary_domain_record_overlay(
    context: &BoundaryRecordOverlayContext<'_>,
    overlay: &mut records::DomainRecordOverlay,
    directives: &[StagedBoundaryDirective],
    include_next_boundary: bool,
) -> Result<Option<PreparedRecordStage>, CanwuError> {
    let requests = directives
        .iter()
        .filter(|staged| {
            include_next_boundary || staged.visibility == StateVisibility::SameBoundary
        })
        .filter_map(|staged| record_mutation_request(staged, None))
        .collect();
    apply_boundary_record_overlay(context, overlay, requests, false)
}

/// Builds the visible overlay of a phase whose record writes are all
/// same-boundary writes and prepares the phase's commit, moving each draft's
/// payload into its record instead of copying it. Only the prepared commit
/// may apply these directives afterwards. A debug build also keeps a copy of
/// each payload, so that it can recompute the commit and compare.
fn extend_boundary_record_overlay_taking_payloads(
    context: &BoundaryRecordOverlayContext<'_>,
    overlay: &mut records::DomainRecordOverlay,
    directives: &mut [StagedBoundaryDirective],
) -> Result<Option<PreparedRecordStage>, CanwuError> {
    let take = overlay.is_empty();
    #[cfg(debug_assertions)]
    let mut taken_payloads = BTreeMap::new();
    let requests = directives
        .iter_mut()
        .filter(|staged| staged.visibility == StateVisibility::SameBoundary)
        .filter_map(|staged| {
            let payload = match &mut staged.directive {
                BoundaryDirective::MutateRecord {
                    mutation:
                        DomainRecordMutation::Create { record }
                        | DomainRecordMutation::Update { record, .. },
                    ..
                } if take => {
                    #[cfg(debug_assertions)]
                    taken_payloads.insert(record.reference.clone(), record.payload.clone());
                    Some(std::mem::take(&mut record.payload))
                }
                _ => None,
            };
            record_mutation_request(staged, payload)
        })
        .collect();
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut prepared = apply_boundary_record_overlay(context, overlay, requests, take)?;
    #[cfg(debug_assertions)]
    if let Some(prepared) = &mut prepared {
        prepared.taken_payloads = taken_payloads;
    }
    Ok(prepared)
}

fn apply_boundary_record_overlay(
    context: &BoundaryRecordOverlayContext<'_>,
    overlay: &mut records::DomainRecordOverlay,
    requests: Vec<records::DomainMutationRequest<'_>>,
    payloads_taken: bool,
) -> Result<Option<PreparedRecordStage>, CanwuError> {
    if requests.is_empty() {
        return Ok(None);
    }
    let prepares_commit = overlay.is_empty();
    let applied = records::apply_mutation_bundle_cow_with_overlay(
        &context.current.domain_records,
        overlay,
        context.schemas,
        context.now,
        &|entity| runtime_current_entity_exists(context.current, entity),
        requests,
    )?;
    validate_domain_dependents_with_records(
        &context.current.plugin_components,
        context.scheduled_actions,
        context.run_configuration,
        &applied.records,
    )?;
    for change in &applied.changes {
        overlay.insert(
            change.current.reference.clone(),
            Arc::clone(&change.current),
        );
    }
    Ok(prepares_commit.then(|| PreparedRecordStage {
        base_roots: context.current.domain_records.roots().clone(),
        applied,
        payloads_taken,
        #[cfg(debug_assertions)]
        taken_payloads: BTreeMap::new(),
    }))
}

fn partition_boundary_visibility(
    directives: Vec<StagedBoundaryDirective>,
) -> (Vec<StagedBoundaryDirective>, Vec<StagedBoundaryDirective>) {
    directives
        .into_iter()
        .partition(|staged| staged.visibility == StateVisibility::SameBoundary)
}

fn partition_knowledge_directives(
    directives: Vec<StagedBoundaryDirective>,
) -> (Vec<StagedBoundaryDirective>, Vec<StagedBoundaryDirective>) {
    directives
        .into_iter()
        .partition(|staged| matches!(staged.directive, BoundaryDirective::PublishKnowledge { .. }))
}

fn allocate_reservations(
    mut offers: Vec<PendingReservationOffer>,
    mut requests: Vec<PendingReservationRequest>,
) -> Result<ReservationAllocationResult, CanwuError> {
    offers.sort_by(|left, right| {
        left.offer
            .pool
            .cmp(&right.offer.pool)
            .then_with(|| left.plugin.cmp(&right.plugin))
            .then_with(|| left.system.cmp(&right.system))
    });
    let mut remaining = BTreeMap::new();
    let mut offer_records = Vec::new();
    for pending in offers {
        if remaining
            .insert(pending.offer.pool.clone(), pending.offer.capacity)
            .is_some()
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!(
                    "reservation pool was offered more than once, including by {}.{}",
                    pending.plugin, pending.system
                ),
            ));
        }
        offer_records.push(ReservationOfferRecord {
            plugin: pending.plugin,
            system: pending.system,
            offer: pending.offer,
        });
    }
    requests.sort_by(|left, right| {
        left.request
            .pool
            .cmp(&right.request.pool)
            .then_with(|| right.request.priority.cmp(&left.request.priority))
            .then_with(|| left.request.tie_break.cmp(&right.request.tie_break))
            .then_with(|| left.reservation.cmp(&right.reservation))
    });
    let mut seen = BTreeSet::new();
    let mut by_reservation = BTreeMap::new();
    let mut request_records = Vec::new();
    let mut records = Vec::new();
    for pending in requests {
        if !seen.insert(pending.reservation.clone()) {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                "reservation request identity is duplicated",
            ));
        }
        request_records.push(ReservationRequestRecord {
            reservation: pending.reservation.clone(),
            request: pending.request.clone(),
        });
        let available = remaining.entry(pending.request.pool.clone()).or_default();
        let granted = pending.request.quantity.min(*available);
        *available -= granted;
        let disposition = if granted == pending.request.quantity {
            ReservationDisposition::Fulfilled
        } else if granted == 0 {
            ReservationDisposition::Rejected
        } else {
            ReservationDisposition::Partial
        };
        let allocation = ReservationAllocation {
            reservation: pending.reservation.clone(),
            pool: pending.request.pool,
            requested: pending.request.quantity,
            granted,
            remaining_after: *available,
            disposition,
        };
        by_reservation.insert(pending.reservation, allocation.clone());
        records.push(allocation);
    }
    Ok(ReservationAllocationResult {
        by_reservation,
        offers: offer_records,
        requests: request_records,
        records,
    })
}
