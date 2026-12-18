use crate::{
    DeliveryDispositionV1, EconomyDeliveryAttemptV1, EconomyObservationGrantV1,
    EconomyObservationHeadV1, EconomyOperationId, EconomyOperationOutcomeV1,
    EconomyPriceObservationV1, EconomyProfileV1, EconomyReferenceRuntimeRecord,
    EconomyReferenceStateV1, EconomyRouteObservationV1, LocalEconomyV1, MonthlyEconomyEvidenceV1,
    MonthlyEconomyFrameV1, PLUGIN_NAME, PLUGIN_NAMESPACE, economy_reference_runtime_reference,
    validate_delivery_attempt, validate_price_observation, validate_route_observation,
};
use canwu_api::{
    ArchiveReachabilityManifest, BoundaryContext, BoundaryDirective, BoundaryPhase,
    BoundaryProposal, BoundarySystemContract, CanwuError, Command, CommandContext, CommandIngress,
    DecisionAction, DecisionOrigin, DecisionTicketState, DomainRecord, DomainRecordDraft,
    DomainRecordMutation, DomainRecordSchema, ErrorCode, IngressClass, IngressPayload, Issuer,
    PayloadSchema, PluginActionDescriptor, PluginArchiveObjectProvider, PluginArchiveRetention,
    PluginIngressDescriptor, PluginIngressPermit, PluginIngressRequest, PluginIngressTarget,
    PluginRegistrar, SimDuration, SimulationPlugin, SimulationView, StateKey, StateVisibility,
    SystemCadence, SystemDirective, canonical_hash,
};
use canwu_economy_reference_content::ExternalityApplicability;
use canwu_force_supply_reference::{
    EconomyExternalityOutcomeVersionV1, ExternalityOutcomeDisposition, ExternalityOutcomeId,
    ExternalityOutcomePacketV1, ForceExternalityCompletionParticipantProviderRecord,
    ForceExternalityCompletionParticipantProviderV1, ForceExternalityOutcomeProviderRecord,
    ForceSupplyRuntimeRecord, force_externality_completion_participant_reference,
    force_externality_outcome_reference, force_supply_runtime_reference,
};
use canwu_resource::{ResourceOperationStatus, ResourceTransferState, resource_runtime_reference};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const ECONOMY_COMMAND: &str = "apply_economy_reference_operation_v1";
pub const ECONOMY_COMMAND_INGRESS: &str = "economy_reference_operation_v1";
pub const ECONOMY_ARCHIVE_COMMIT_INGRESS: &str = "economy_archive_commit_v1";
pub const ECONOMY_ARCHIVE_RETENTION_ACK_INGRESS: &str = "economy_archive_retention_ack_v1";
/// BLAKE3, lowercase hex, of `canwu-economy-reference 0.26.0 semantics: run
/// budget partitions in ascending key order, run budget digest of its header,
/// it pins the archived resource outcome of each consumption intent it holds
/// for the resource archive horizon, refuses a consumption intent whose
/// operation key's outcome is archived behind the line and reads a resource
/// record behind its cut as missing` (one line, one space after each comma
/// and colon; G-140). Before G-140 it ended at "run budget digest of its
/// header" (`036367795b30cb4717d33573d156add68bea1d172cec7b49032d5574c2b1420a`).
pub const ECONOMY_SEMANTIC_HASH: &str =
    "c1b679b5bf2a567b9b9ec5831076e7ba9d577895dcb4f77f5e5b7a46dea0e508";
/// The event of an operation skipped because the root had no room for its
/// result; [`economy_operation_skip`] reads it back.
pub const ECONOMY_OPERATION_SKIPPED_EVENT: &str = "canwu.economy-reference.operation_skipped.v1";
static ECONOMY_ARCHIVE_PERMIT: OnceLock<PluginIngressPermit> = OnceLock::new();
static ECONOMY_ARCHIVE_ACK_PERMIT: OnceLock<PluginIngressPermit> = OnceLock::new();

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EconomyArchiveIngressReceiptV1 {
    pub ingress: canwu_api::IngressReceipt,
    pub retention_handle_id: String,
    pub directory_root: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct EconomyArchiveRetentionAcknowledgementV1 {
    receipt: crate::EconomyArchiveMaintenanceReceiptV1,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[allow(clippy::large_enum_variant)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum EconomyOperationV1 {
    RegisterProfile {
        profile: EconomyProfileV1,
    },
    RegisterLocalEconomy {
        economy: LocalEconomyV1,
    },
    GrantObservation {
        grant: EconomyObservationGrantV1,
    },
    AuthorizeResourceConsumption {
        intent: canwu_resource::ResourceConsumptionIntentV1,
    },
    RetireResourceConsumption {
        intent: canwu_resource::ResourceConsumptionIntentId,
        authoritative_resource_state: canwu_api::DomainRecordVersionRef,
        outcome_id: canwu_resource::ResourceOperationOutcomeId,
    },
    SelectDecision {
        economy: crate::LocalEconomyId,
        decision: crate::GrainDecision,
        selection: EconomyDecisionSelectionV1,
    },
    SelectResiliencePosture {
        economy: crate::LocalEconomyId,
        posture: String,
        selection: EconomyDecisionSelectionV1,
    },
    /// Grant, prepare, consume, and release must cite the force runtime version
    /// that is current when the operation applies; an older citation is
    /// rejected with `domain_record_version_conflict`.
    GrantCompletionParticipant {
        request: canwu_resource::RequestExternalCompletionParticipantGrantV1,
    },
    PrepareCompletionParticipant {
        request: canwu_resource::PrepareExternalCompletionParticipantGrantV1,
    },
    ConsumeCompletionParticipant {
        request: canwu_resource::ConsumeExternalCompletionParticipantGrantV1,
    },
    CompleteCompletionParticipant {
        request: canwu_resource::CompleteExternalCompletionParticipantGrantV1,
    },
    ReleaseCompletionParticipant {
        request: canwu_resource::ReleaseExternalCompletionParticipantGrantV1,
    },
    ExpireCompletionParticipants {
        request: canwu_resource::ExpireExternalCompletionParticipantGrantsV1,
    },
    /// Must cite its provider record's current version.
    RecordRouteObservation {
        observation: EconomyRouteObservationV1,
    },
    PublishRouteProvider {
        payload: crate::EconomyRouteProviderPayloadV1,
    },
    /// Must cite its provider record's current version.
    RecordPriceObservation {
        observation: EconomyPriceObservationV1,
    },
    PublishPriceProvider {
        payload: crate::EconomyPriceProviderPayloadV1,
    },
    RecordDeliveryAttempt {
        attempt: EconomyDeliveryAttemptV1,
    },
    CloseMonth {
        economy: crate::LocalEconomyId,
        evidence: MonthlyEconomyEvidenceV1,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EconomyDecisionSelectionV1 {
    pub ticket: canwu_api::DecisionTicketId,
    pub option_id: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct EconomyCommandV1 {
    pub holder: canwu_api::KnowledgeHolderRef,
    pub operation_id: EconomyOperationId,
    pub expected_runtime_revision: u64,
    pub operation: EconomyOperationV1,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct AdmittedEconomyCommandV1 {
    value: EconomyCommandV1,
    input_digest: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EconomyReferencePlugin;

fn economy_archive_reachability(
    view: &SimulationView<'_>,
    provider: &dyn PluginArchiveObjectProvider,
    manifest: &mut ArchiveReachabilityManifest,
) -> Result<(), CanwuError> {
    let Some(record) = view.typed_domain_record(&economy_reference_runtime_reference())? else {
        return Ok(());
    };
    let state = record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
    canwu_force_supply_reference::extend_archive_reachability::<
        crate::EconomyArchiveKeyV1,
        crate::EconomyArchivePayloadV1,
    >(
        crate::ECONOMY_ARCHIVE_DOMAIN,
        state.archive_head.directory_root.as_deref(),
        state
            .archive_retention_handles
            .values()
            .map(|handle| handle.directory_root.clone()),
        provider,
        manifest,
    )
}

/// Economy's pin participant of the resource archive
/// ([`canwu_resource::RESOURCE_ARCHIVE_PIN_ARCHIVE`], G-140 §4): for every
/// authorized resource consumption intent economy holds, it pins
/// `Outcome(operation_key)`, which retiring the intent reads. Holder labels
/// are `consumption-intent:<id>`.
///
/// Economy's externality system also reads, for a force-supply externality
/// intent economy has not answered, that externality's resource outcome,
/// allocation leg and consumption. Force-supply holds that object, so
/// force-supply's own participant pins those records, not this one.
///
/// An intent is authorized before its consumption settles, so economy pins
/// its outcome from the time it is hot and never first holds an already
/// archived record. It reads only the economy root, at the resource owner's
/// cut, at O(held intents).
fn economy_resource_archive_pins(
    view: &SimulationView<'_>,
    pins: &mut canwu_api::ArchivePins<'_>,
) -> Result<(), CanwuError> {
    let Some(record) = view.typed_domain_record(&economy_reference_runtime_reference())? else {
        return Ok(());
    };
    let state = record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
    for (id, intent) in &state.resource_consumption_intents {
        let label = format!("consumption-intent:{id}");
        let holder = if label.len() <= 128 {
            label
        } else {
            format!(
                "consumption-intent#{}",
                canonical_hash(
                    "canwu.economy-reference.resource-archive-pin-holder.v1",
                    &label
                )?
            )
        };
        let key = canwu_resource::resource_archive_pin_key(
            &canwu_resource::ResourceTerminalRecordKeyV1::Outcome(intent.operation_key.clone()),
        )
        .map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidPayload,
                format!("economy resource archive pin key failed: {error}"),
            )
        })?;
        pins.pin(&key, &holder)?;
    }
    Ok(())
}

impl SimulationPlugin for EconomyReferencePlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn semantic_hash(&self) -> &'static str {
        ECONOMY_SEMANTIC_HASH
    }

    fn validate_activation(&self, records: &[DomainRecord]) -> Result<(), CanwuError> {
        let matching: Vec<_> = records
            .iter()
            .filter(|record| {
                record
                    .reference
                    .kind
                    .matches_type::<EconomyReferenceRuntimeRecord>()
            })
            .collect();
        if matching.len() > 1 {
            return Err(invalid(
                "economy-reference activation contains multiple runtime roots",
            ));
        }
        if let Some(record) = matching.first() {
            let state = record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
            state.validate()?;
            if record.reference != economy_reference_runtime_reference().into_untyped()
                || record.version != state.revision
                || state.draft()?.payload != record.payload
            {
                return Err(invalid(
                    "economy-reference activation runtime identity or payload differs",
                ));
            }
        }
        for record in records.iter().filter(|record| {
            record
                .reference
                .kind
                .matches_type::<ForceExternalityOutcomeProviderRecord>()
        }) {
            let outcome = record.decode_payload::<ForceExternalityOutcomeProviderRecord>()?;
            let mut detached = outcome.clone();
            let recorded = std::mem::take(&mut detached.semantic_digest);
            if record.owner != PLUGIN_NAME
                || record.reference
                    != force_externality_outcome_reference(&outcome.id).into_untyped()
                || record.version != outcome.revision
                || recorded
                    != canonical_hash(
                        "canwu.force-supply.economy-externality-outcome.v1",
                        &detached,
                    )?
            {
                return Err(invalid(
                    "economy externality provider record is forged or misidentified",
                ));
            }
        }
        for record in records.iter().filter(|record| {
            record
                .reference
                .kind
                .matches_type::<ForceExternalityCompletionParticipantProviderRecord>()
        }) {
            let payload =
                record.decode_payload::<ForceExternalityCompletionParticipantProviderRecord>()?;
            if record.owner != PLUGIN_NAME
                || payload.provider_plugin != PLUGIN_NAME
                || record.reference
                    != force_externality_completion_participant_reference(
                        &payload.participant.grant.acquisition,
                    )
                    .into_untyped()
                || payload.clone().seal()? != payload
            {
                return Err(invalid(
                    "economy externality completion participant provider is forged",
                ));
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        registrar.register_archive_reachability_participant(economy_archive_reachability)?;
        registrar.register_archive_pin_participant(
            &[canwu_resource::RESOURCE_ARCHIVE_PIN_ARCHIVE],
            economy_resource_archive_pins,
        )?;
        registrar.register_record_schema(DomainRecordSchema::for_record::<
            EconomyReferenceRuntimeRecord,
        >())?;
        registrar.register_record_schema(DomainRecordSchema::for_record::<
            ForceExternalityOutcomeProviderRecord,
        >())?;
        registrar.register_record_schema(DomainRecordSchema::for_record::<
            ForceExternalityCompletionParticipantProviderRecord,
        >())?;
        registrar.register_record_schema(DomainRecordSchema::for_record::<
            crate::EconomyRouteProviderRecord,
        >())?;
        registrar.register_record_schema(DomainRecordSchema::for_record::<
            crate::EconomyPriceProviderRecord,
        >())?;
        registrar.register_command(
            PluginActionDescriptor {
                name: ECONOMY_COMMAND.to_owned(),
                description: "Submit one holder-authorized local-economy operation".to_owned(),
                payload_schema: PayloadSchema::Any,
                reads: vec![economy_state_key()],
                writes: Vec::new(),
            },
            admit_economy_command,
        )?;
        registrar.register_ingress(PluginIngressDescriptor {
            name: ECONOMY_COMMAND_INGRESS.to_owned(),
            description: "Settle one admitted local-economy operation".to_owned(),
            class: IngressClass::Decision,
            payload_schema: PayloadSchema::Any,
        })?;
        let archive_permit = registrar.register_internal_ingress_with_archive_retention(
            PluginIngressDescriptor {
                name: ECONOMY_ARCHIVE_COMMIT_INGRESS.to_owned(),
                description: "Commit one verified economy archive batch".to_owned(),
                class: IngressClass::ScheduledSystem,
                payload_schema: PayloadSchema::Any,
            },
            crate::ECONOMY_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
            vec![
                "/directory_root".to_owned(),
                "/retention/directory_root".to_owned(),
            ],
        )?;
        let _ = ECONOMY_ARCHIVE_PERMIT.set(archive_permit);
        let ack_permit = registrar.register_internal_ingress(PluginIngressDescriptor {
            name: ECONOMY_ARCHIVE_RETENTION_ACK_INGRESS.to_owned(),
            description: "Acknowledge economy archive retention finalization".to_owned(),
            class: IngressClass::Acknowledgement,
            payload_schema: PayloadSchema::Any,
        })?;
        let _ = ECONOMY_ARCHIVE_ACK_PERMIT.set(ack_permit);

        let mut apply = BoundarySystemContract::new(
            "apply-economy-reference-operation-v1",
            BoundaryPhase::DomainDeltaProposal,
            SystemCadence::EventDriven,
        );
        apply.reads = vec![
            StateKey::core_decisions(),
            StateKey::core_ingress(),
            economy_state_key(),
            StateKey::new(canwu_resource::PLUGIN_NAMESPACE, "runtime"),
            canwu_resource::resource_hot_terminal_state_key(),
            StateKey::new(canwu_force_supply_reference::PLUGIN_NAMESPACE, "runtime"),
            StateKey::new(PLUGIN_NAMESPACE, "route-observation-provider"),
            StateKey::new(PLUGIN_NAMESPACE, "price-observation-provider"),
            externality_outcome_state_key(),
            externality_participant_state_key(),
        ];
        apply.writes = vec![
            economy_state_key(),
            StateKey::new(PLUGIN_NAMESPACE, "route-observation-provider"),
            StateKey::new(PLUGIN_NAMESPACE, "price-observation-provider"),
            externality_outcome_state_key(),
            externality_participant_state_key(),
        ];
        apply.emits = vec![
            "canwu.economy-reference.operation_applied.v1".to_owned(),
            "canwu.economy-reference.operation_rejected.v1".to_owned(),
            ECONOMY_OPERATION_SKIPPED_EVENT.to_owned(),
            "canwu.economy-reference.month_closed.v1".to_owned(),
        ];
        apply.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(apply, apply_economy_ingress)?;

        let mut externalities = BoundarySystemContract::new(
            "apply-force-requisition-externalities-v1",
            BoundaryPhase::HistoricalCandidateEvaluation,
            SystemCadence::EventDriven,
        );
        externalities.reads = vec![
            economy_state_key(),
            StateKey::new(canwu_resource::PLUGIN_NAMESPACE, "runtime"),
            canwu_resource::resource_hot_terminal_state_key(),
            StateKey::new(canwu_force_supply_reference::PLUGIN_NAMESPACE, "runtime"),
            externality_outcome_state_key(),
            externality_participant_state_key(),
        ];
        externalities.writes = vec![
            economy_state_key(),
            externality_outcome_state_key(),
            externality_participant_state_key(),
        ];
        externalities.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(externalities, apply_force_externalities)?;

        let mut acknowledge = BoundarySystemContract::new(
            "acknowledge-force-requisition-externalities-v1",
            BoundaryPhase::StrategicAggregation,
            SystemCadence::EventDriven,
        );
        acknowledge.reads = vec![
            StateKey::new(canwu_force_supply_reference::PLUGIN_NAMESPACE, "runtime"),
            economy_state_key(),
            externality_outcome_state_key(),
            externality_participant_state_key(),
        ];
        acknowledge.plugin_ingress_targets = vec![PluginIngressTarget {
            target_plugin: canwu_force_supply_reference::PLUGIN_NAME.to_owned(),
            packet_type: canwu_force_supply_reference::FORCE_EXTERNALITY_OUTCOME_INGRESS.to_owned(),
        }];
        acknowledge.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(acknowledge, acknowledge_force_externalities)?;

        let mut validate = BoundarySystemContract::new(
            "validate-economy-reference-state-v1",
            BoundaryPhase::InvariantValidation,
            SystemCadence::EventDriven,
        );
        validate.reads = vec![economy_state_key()];
        validate.visibility = StateVisibility::SameBoundary;
        registrar.register_boundary_system(validate, validate_economy_candidate)
    }
}

pub fn economy_command(value: &EconomyCommandV1) -> Result<Command, serde_json::Error> {
    Ok(Command::Plugin {
        plugin: PLUGIN_NAME.to_owned(),
        command: ECONOMY_COMMAND.to_owned(),
        payload: serde_json::to_value(value)?,
    })
}

fn admit_economy_command(
    view: &SimulationView<'_>,
    context: &CommandContext,
    payload: &Value,
) -> Result<Vec<SystemDirective>, CanwuError> {
    if context.ingress == CommandIngress::LegacyDirect {
        return Err(CanwuError::new(
            ErrorCode::MixedCommandIngress,
            "economy-reference operations require tracked command ingress",
        ));
    }
    let value: EconomyCommandV1 = decode(payload, "economy-reference command")?;
    require_holder_authority(context, &value.holder)?;
    let input_digest = canonical_hash("canwu.economy.operation-input.v1", &value)?;
    let record = view
        .typed_domain_record(&economy_reference_runtime_reference())?
        .ok_or_else(|| missing("economy-reference runtime is unavailable"))?;
    let state = record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
    if let Some(existing) = economy_operation_outcome(&state, view, &value.operation_id)? {
        if existing.input_digest == input_digest {
            return Ok(Vec::new());
        }
        return Err(CanwuError::new(
            ErrorCode::IdempotencyConflict,
            "economy operation ID was reused with different input",
        ));
    }
    Ok(vec![SystemDirective::EnqueuePluginIngress {
        after: SimDuration::ZERO,
        packet_type: ECONOMY_COMMAND_INGRESS.to_owned(),
        priority: 0,
        payload: encode(&AdmittedEconomyCommandV1 {
            value: value.clone(),
            input_digest,
        })?,
        affected: vec![holder_entity(&value.holder)],
    }])
}

#[allow(clippy::too_many_lines)]
fn apply_economy_ingress(
    view: &SimulationView<'_>,
    context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let Some(record) = view
        .typed_domain_record(&economy_reference_runtime_reference())?
        .cloned()
    else {
        return Ok(BoundaryProposal::default());
    };
    let mut state = record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
    let mut changed = false;
    let mut directives = Vec::new();
    for ingress_id in &context.admitted_ingress {
        let Some(ingress) = view.ingress(*ingress_id)? else {
            continue;
        };
        let IngressPayload::Plugin {
            plugin,
            packet_type,
            payload,
            ..
        } = &ingress.payload
        else {
            continue;
        };
        if plugin != PLUGIN_NAME {
            continue;
        }
        if packet_type == ECONOMY_ARCHIVE_COMMIT_INGRESS {
            let commit: crate::VerifiedEconomyArchiveCommitV1 =
                decode(payload, "verified economy archive commit")?;
            let externality_records = archive_externality_retirements(view, &state, &commit)?;
            state.apply_economy_archive_commit(&commit)?;
            state.revision = state
                .revision
                .checked_add(1)
                .ok_or_else(|| invalid("economy archive revision overflowed"))?;
            changed = true;
            directives.extend(externality_records);
            continue;
        }
        if packet_type == ECONOMY_ARCHIVE_RETENTION_ACK_INGRESS {
            let acknowledgement: EconomyArchiveRetentionAcknowledgementV1 =
                decode(payload, "economy archive retention acknowledgement")?;
            // The handle leaves the root and its receipts fold into the
            // receipt chain; a second acknowledgement of the same handle
            // finds nothing to fold and settles as a no-op.
            let folded = canwu_force_supply_reference::settle_package_archive_acknowledgement(
                crate::ECONOMY_ARCHIVE_DOMAIN,
                &mut state.archive_receipt_chain,
                &mut state.archive_retention_handles,
                &mut state.archive_maintenance_receipts,
                &acknowledgement.receipt,
            )?;
            if folded > 0 {
                state.revision = state
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("economy archive revision overflowed"))?;
                changed = true;
            }
            continue;
        }
        if packet_type != ECONOMY_COMMAND_INGRESS {
            continue;
        }
        let admitted: AdmittedEconomyCommandV1 = decode(payload, "admitted economy operation")?;
        // An operation ID settles once. Admission refuses a reused ID, but two
        // commands admitted before either settles are both queued: a repeat
        // of the settled input is a no-op, and a repeat with other input is
        // skipped with a visible event rather than failing the boundary, which
        // could never be stepped past.
        let settled_digest = economy_operation_outcome(&state, view, &admitted.value.operation_id)?
            .map(|existing| existing.input_digest);
        if let Some(settled_digest) = settled_digest {
            if settled_digest != admitted.input_digest {
                directives.push(BoundaryDirective::Emit {
                    event_type: "canwu.economy-reference.operation_rejected.v1".to_owned(),
                    summary: format!(
                        "economy operation {} skipped: its ID already settled with different input",
                        admitted.value.operation_id
                    ),
                    affected: vec![holder_entity(&admitted.value.holder)],
                });
            }
            continue;
        }
        if admitted.value.expected_runtime_revision != state.revision {
            match settle_rejection(
                &mut state,
                &admitted,
                context.at,
                &ErrorCode::DomainRecordVersionConflict,
                "economy runtime revision is stale".to_owned(),
            )? {
                Some(shortage) => directives.push(operation_skipped(&admitted, shortage)),
                None => changed = true,
            }
            continue;
        }
        let mut candidate = state.clone();
        let mut operation_directives = Vec::new();
        let result = apply_operation(
            view,
            &mut candidate,
            &admitted.value,
            context.at,
            &mut operation_directives,
        )
        .and_then(|month_closed| match candidate.exceeded_record_cap() {
            // A result that passes a bounded collection of the root is a
            // rejection, which the root has room to record.
            Some((collection, true)) => Err(CanwuError::new(
                ErrorCode::QueryBudgetExceeded,
                format!("economy {collection} hot cap requires archive progress"),
            )),
            Some((collection, false)) => Err(CanwuError::new(
                ErrorCode::QueryBudgetExceeded,
                format!("economy {collection} limit is reached"),
            )),
            None => Ok(month_closed),
        });
        match result {
            Ok(month_closed) => {
                candidate.revision = candidate
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("economy runtime revision overflowed"))?;
                candidate.outcomes.insert(
                    admitted.value.operation_id.clone(),
                    EconomyOperationOutcomeV1 {
                        id: admitted.value.operation_id.clone(),
                        input_digest: admitted.input_digest.clone(),
                        applied: true,
                        rejection_code: None,
                        rejection_reason: None,
                        settled_at: context.at,
                    },
                );
                // Room is measured on the result, its outcome included. A
                // result that does not fit is skipped: the root stays as it
                // was, nothing is recorded under the operation ID, and the
                // same command settles when sent again once an archive
                // commit has made room.
                let encoded_len = candidate.encoded_len()?;
                if let Some(shortage) = candidate.outcome_room_shortage(encoded_len) {
                    directives.push(operation_skipped(&admitted, shortage));
                    continue;
                }
                candidate.validate_encoded(encoded_len)?;
                state = candidate;
                changed = true;
                directives.extend(operation_directives);
                directives.push(BoundaryDirective::Emit {
                    event_type: "canwu.economy-reference.operation_applied.v1".to_owned(),
                    summary: format!("economy operation {} applied", admitted.value.operation_id),
                    affected: vec![holder_entity(&admitted.value.holder)],
                });
                if month_closed {
                    directives.push(BoundaryDirective::Emit {
                        event_type: "canwu.economy-reference.month_closed.v1".to_owned(),
                        summary: "local economy monthly evidence closed".to_owned(),
                        affected: vec![holder_entity(&admitted.value.holder)],
                    });
                }
            }
            Err(error) if expected_domain_rejection(&error) => {
                if let Some(shortage) = settle_rejection(
                    &mut state,
                    &admitted,
                    context.at,
                    &error.code,
                    error.message,
                )? {
                    directives.push(operation_skipped(&admitted, shortage));
                    continue;
                }
                changed = true;
                directives.push(BoundaryDirective::Emit {
                    event_type: "canwu.economy-reference.operation_rejected.v1".to_owned(),
                    summary: format!("economy operation {} rejected", admitted.value.operation_id),
                    affected: vec![holder_entity(&admitted.value.holder)],
                });
            }
            Err(error) => return Err(error),
        }
    }
    if changed {
        // Each packet that changes the root advances the runtime revision, so
        // a later command of this boundary that expected the revision before
        // the change is stale. The root is written once per boundary, though,
        // and its revision is its record version: it ends one past the
        // version it started from however many packets changed it. Without
        // this, a boundary that settled two such packets could never commit.
        state.revision = record
            .version
            .checked_add(1)
            .ok_or_else(|| invalid("economy runtime revision overflowed"))?;
        directives.push(BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Update {
                record: state.draft()?,
                expected_version: record.version,
            },
            summary: "settle economy-reference operations".to_owned(),
        });
    }
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

/// Records an operation's rejection, or, when the root has no room for its
/// outcome, leaves the root as it was and returns why.
fn settle_rejection(
    state: &mut EconomyReferenceStateV1,
    admitted: &AdmittedEconomyCommandV1,
    settled_at: canwu_api::SimTime,
    code: &ErrorCode,
    reason: String,
) -> Result<Option<canwu_force_supply_reference::PackageRootShortageV1>, CanwuError> {
    let revision = state.revision;
    state.revision = revision
        .checked_add(1)
        .ok_or_else(|| invalid("economy runtime revision overflowed on rejection"))?;
    state.outcomes.insert(
        admitted.value.operation_id.clone(),
        EconomyOperationOutcomeV1 {
            id: admitted.value.operation_id.clone(),
            input_digest: admitted.input_digest.clone(),
            applied: false,
            rejection_code: Some(error_code(code).to_owned()),
            rejection_reason: Some(reason),
            settled_at,
        },
    );
    let encoded_len = state.encoded_len()?;
    if let Some(shortage) = state.outcome_room_shortage(encoded_len) {
        state.revision = revision;
        state.outcomes.remove(&admitted.value.operation_id);
        return Ok(Some(shortage));
    }
    state.validate_encoded(encoded_len)?;
    Ok(None)
}

/// The event of an operation skipped because the root has no room for its
/// result: nothing is recorded under its ID, and the command rebuilt against
/// the current runtime revision settles under it once an archive commit has
/// made room (the commit and its acknowledgement advance the revision, so
/// the same command re-sent unchanged is a stale rejection).
fn operation_skipped(
    admitted: &AdmittedEconomyCommandV1,
    shortage: canwu_force_supply_reference::PackageRootShortageV1,
) -> BoundaryDirective {
    BoundaryDirective::Emit {
        event_type: ECONOMY_OPERATION_SKIPPED_EVENT.to_owned(),
        summary: canwu_force_supply_reference::PackageOperationSkipV1 {
            operation_id: admitted.value.operation_id.to_string(),
            shortage,
        }
        .summary(),
        affected: vec![holder_entity(&admitted.value.holder)],
    }
}

/// The economy operation `event` reports skipped for room, if it is an
/// [`ECONOMY_OPERATION_SKIPPED_EVENT`].
#[must_use]
pub fn economy_operation_skip(
    event: &canwu_api::SimEvent,
) -> Option<canwu_force_supply_reference::PackageOperationSkipV1> {
    canwu_force_supply_reference::PackageOperationSkipV1::from_event(
        event,
        PLUGIN_NAME,
        ECONOMY_OPERATION_SKIPPED_EVENT,
    )
}

/// The settled outcome of an economy operation, hot in `state` or archived
/// in the package archive `provider` serves, or `None` when the operation
/// never settled: never admitted, still queued, or skipped for room. An
/// archived outcome is the record the archive commit took out of the root,
/// read through the head's lookup index. Inside a boundary pass the view; a
/// host passes its runtime handle or its store.
pub fn economy_operation_outcome(
    state: &EconomyReferenceStateV1,
    provider: &dyn PluginArchiveObjectProvider,
    operation: &EconomyOperationId,
) -> Result<Option<EconomyOperationOutcomeV1>, CanwuError> {
    if let Some(outcome) = state.outcomes.get(operation) {
        return Ok(Some(outcome.clone()));
    }
    match archived_economy_record(
        provider,
        state,
        &crate::EconomyArchiveKeyV1::OperationOutcome(operation.clone()),
    )? {
        Some(record) => {
            let crate::EconomyArchivePayloadV1::OperationOutcome(outcome) = record.payload else {
                return Err(invalid(
                    "economy archive operation membership has the wrong payload",
                ));
            };
            Ok(Some(outcome))
        }
        None => Ok(None),
    }
}

fn archived_economy_record(
    provider: &dyn PluginArchiveObjectProvider,
    state: &EconomyReferenceStateV1,
    key: &crate::EconomyArchiveKeyV1,
) -> Result<
    Option<
        canwu_force_supply_reference::PackageArchiveRecordV1<
            crate::EconomyArchiveKeyV1,
            crate::EconomyArchivePayloadV1,
        >,
    >,
    CanwuError,
> {
    canwu_force_supply_reference::load_package_archive_record(
        crate::ECONOMY_ARCHIVE_DOMAIN,
        &state.archive_head,
        provider,
        key,
    )
}

#[allow(clippy::too_many_lines)]
fn apply_operation(
    view: &SimulationView<'_>,
    state: &mut EconomyReferenceStateV1,
    command: &EconomyCommandV1,
    now: canwu_api::SimTime,
    directives: &mut Vec<BoundaryDirective>,
) -> Result<bool, CanwuError> {
    match &command.operation {
        EconomyOperationV1::RegisterProfile { profile } => {
            profile.validate()?;
            if state
                .profiles
                .insert(profile.id.clone(), profile.clone())
                .is_some()
            {
                return Err(CanwuError::new(
                    ErrorCode::DuplicateDomainRecord,
                    "economy profile already exists",
                ));
            }
            Ok(false)
        }
        EconomyOperationV1::RegisterLocalEconomy { economy } => {
            if economy.manager != command.holder
                || economy.revision == 0
                || economy.population_wellbeing_per_mille > 1_000
                || economy.cooperation_per_mille > 1_000
                || economy.pending_harvest_penalty_per_mille > 1_000
                || !state.profiles.contains_key(&economy.profile)
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "local economy manager or profile is invalid",
                ));
            }
            if state
                .local_economies
                .insert(economy.id.clone(), economy.clone())
                .is_some()
            {
                return Err(CanwuError::new(
                    ErrorCode::DuplicateDomainRecord,
                    "local economy already exists",
                ));
            }
            Ok(false)
        }
        EconomyOperationV1::GrantObservation { grant } => {
            if grant.confidence_per_mille > 1_000
                || grant.scopes.is_empty()
                || grant.scopes.iter().any(|scope| {
                    !state
                        .local_economies
                        .values()
                        .any(|economy| &economy.scope == scope && economy.manager == command.holder)
                })
            {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "observation grant is outside the manager's local economy scopes",
                ));
            }
            state
                .observation_grants
                .insert(grant.id.clone(), grant.clone());
            for scope in &grant.scopes {
                let key = crate::holder_scope_index_key(&grant.holder, scope)?;
                if state
                    .observation_grant_by_holder_scope
                    .insert(key, grant.id.clone())
                    .is_some()
                {
                    return Err(CanwuError::new(
                        ErrorCode::DuplicateDomainRecord,
                        "economy holder/scope already has an observation grant",
                    ));
                }
            }
            Ok(false)
        }
        EconomyOperationV1::AuthorizeResourceConsumption { intent } => {
            intent
                .validate()
                .map_err(|error| invalid(error.to_string()))?;
            if intent.provider_plugin != PLUGIN_NAME
                || intent.status != canwu_resource::ResourceConsumptionIntentStatusV1::Authorized
                || state.resource_consumption_intents.contains_key(&intent.id)
                || state.resource_consumption_intents.values().any(|existing| {
                    existing.operation_key == intent.operation_key
                        || existing.consumption_id == intent.consumption_id
                })
            {
                return Err(invalid(
                    "economy resource consumption intent is invalid or duplicated",
                ));
            }
            // The intent pins its key's outcome (G-140, §4; CM Design's D1):
            // a key whose outcome the resource archive holds behind the line
            // cannot be pinned, so the reused key is this command's recorded
            // refusal, never a failed boundary.
            if resource_outcome_archived_behind_line(view, &intent.operation_key)? {
                return Err(CanwuError::new(
                    ErrorCode::IdempotencyConflict,
                    "economy resource consumption intent reuses an operation key whose resource \
                     outcome is archived behind the resource archive line",
                ));
            }
            state
                .resource_consumption_intents
                .insert(intent.id.clone(), intent.clone());
            Ok(false)
        }
        EconomyOperationV1::RetireResourceConsumption {
            intent,
            authoritative_resource_state,
            outcome_id,
        } => {
            let authorized = state
                .resource_consumption_intents
                .get(intent)
                .cloned()
                .ok_or_else(|| missing("economy resource consumption intent is unavailable"))?;
            let other_provider = || {
                CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "resource consumption retirement cites another provider",
                )
            };
            if authoritative_resource_state.record != resource_runtime_reference().into_untyped() {
                return Err(other_provider());
            }
            // Only retained evidence holds the cited version's body. An
            // outcome is written once, so the live resource runtime, or its
            // package archive once archiving moves the outcome out, shows it
            // in a sealed run and its replay alike.
            if !cites_known_version(view, authoritative_resource_state)? {
                return Err(missing(
                    "resource consumption outcome source is unavailable",
                ));
            }
            let record = view
                .typed_domain_record(&resource_runtime_reference())?
                .ok_or_else(|| missing("resource runtime is unavailable"))?;
            if record.owner != canwu_resource::PLUGIN_NAME {
                return Err(other_provider());
            }
            let (_, resource) = canwu_resource::resource_root_in_view(
                view,
                [canwu_resource::ResourceTerminalRecordKeyV1::Outcome(
                    authorized.operation_key.clone(),
                )],
            )?
            .ok_or_else(|| missing("resource runtime is unavailable"))?;
            let outcome = resource_outcome(view, &resource, &authorized.operation_key)?
                .ok_or_else(|| missing("resource consumption outcome is unavailable"))?;
            if &outcome.id != outcome_id
                || outcome.status != ResourceOperationStatus::Applied
                || outcome.result_ref
                    != Some(canwu_resource::ResourceRecordRefV1::Consumption(
                        authorized.consumption_id.clone(),
                    ))
            {
                return Err(invalid(
                    "resource consumption retirement does not cite its applied outcome",
                ));
            }
            state.resource_consumption_intents.remove(intent);
            Ok(false)
        }
        EconomyOperationV1::SelectDecision {
            economy,
            decision,
            selection,
        } => {
            validate_economy_decision_command(view, command, selection)?;
            if selection.option_id != grain_decision_option_id(*decision) {
                return Err(invalid("economy decision option does not match its branch"));
            }
            let value = state
                .local_economies
                .get_mut(economy)
                .ok_or_else(|| missing("local economy is unavailable"))?;
            require_manager(value, &command.holder)?;
            value.latest_decision = *decision;
            value.revision = value
                .revision
                .checked_add(1)
                .ok_or_else(|| invalid("local economy revision overflowed"))?;
            Ok(false)
        }
        EconomyOperationV1::SelectResiliencePosture {
            economy,
            posture,
            selection,
        } => {
            validate_economy_decision_command(view, command, selection)?;
            let value = state
                .local_economies
                .get(economy)
                .ok_or_else(|| missing("local economy is unavailable"))?;
            require_manager(value, &command.holder)?;
            if posture.is_empty() || posture.len() > 192 || selection.option_id != *posture {
                return Err(invalid("economy resilience posture is invalid"));
            }
            state
                .resilience_postures
                .insert(economy.clone(), posture.clone());
            Ok(false)
        }
        EconomyOperationV1::GrantCompletionParticipant { request } => {
            validate_completion_coordinator(view, request)?;
            state.grant_completion_participant(request.clone())?;
            publish_externality_participant_provider(
                view,
                state,
                &request.acquisition,
                directives,
            )?;
            Ok(false)
        }
        EconomyOperationV1::PrepareCompletionParticipant { request } => {
            let participant = state
                .completion_participants
                .get(&request.acquisition)
                .ok_or_else(|| missing("economy completion participant is unavailable"))?;
            validate_completion_coordinator_transition(
                view,
                &request.coordinator_source,
                participant,
                None,
            )?;
            state.prepare_completion_participant(request.clone())?;
            publish_externality_participant_provider(
                view,
                state,
                &request.acquisition,
                directives,
            )?;
            Ok(false)
        }
        EconomyOperationV1::ConsumeCompletionParticipant { request } => {
            let participant = state
                .completion_participants
                .get(&request.certificate.acquisition)
                .ok_or_else(|| missing("economy completion participant is unavailable"))?;
            validate_completion_coordinator_transition(
                view,
                &request.coordinator_source,
                participant,
                Some(&request.certificate),
            )?;
            state.consume_completion_participant(request.clone())?;
            publish_externality_participant_provider(
                view,
                state,
                &request.certificate.acquisition,
                directives,
            )?;
            Ok(false)
        }
        EconomyOperationV1::CompleteCompletionParticipant { request } => {
            state.complete_completion_participant(request)?;
            publish_externality_participant_provider(
                view,
                state,
                &request.acquisition,
                directives,
            )?;
            Ok(false)
        }
        EconomyOperationV1::ReleaseCompletionParticipant { request } => {
            let participant = state
                .completion_participants
                .get(&request.acquisition)
                .ok_or_else(|| missing("economy completion participant is unavailable"))?;
            validate_completion_coordinator_transition(
                view,
                &request.coordinator_source,
                participant,
                None,
            )?;
            state.release_completion_participant(request.clone())?;
            publish_externality_participant_provider(
                view,
                state,
                &request.acquisition,
                directives,
            )?;
            Ok(false)
        }
        EconomyOperationV1::ExpireCompletionParticipants { request } => {
            let before = state.completion_participants.clone();
            state.expire_completion_participants(request)?;
            let changed = state
                .completion_participants
                .iter()
                .filter(|(id, participant)| before.get(*id) != Some(*participant))
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            for acquisition in changed {
                publish_externality_participant_provider(view, state, &acquisition, directives)?;
            }
            Ok(false)
        }
        EconomyOperationV1::RecordRouteObservation { observation } => {
            require_observation_grant(
                state,
                &command.holder,
                &observation.target_scope,
                &observation.holder,
            )?;
            let mut sealed = observation.clone();
            sealed.semantic_digest.clear();
            sealed.semantic_digest = canonical_hash("canwu.economy.route-observation.v1", &sealed)?;
            validate_route_observation(&sealed)?;
            validate_source_versions(view, &sealed.source_versions)?;
            validate_route_provider_payload(view, &sealed)?;
            state.index_route_observation(&sealed)?;
            state
                .route_heads_by_holder_scope
                .entry(crate::holder_scope_index_key(
                    &sealed.holder,
                    &sealed.target_scope,
                )?)
                .or_default()
                .insert(
                    crate::route_head_index_key(&sealed.route_key, &sealed.source_scope),
                    sealed.id.clone(),
                );
            state.route_observations.insert(sealed.id.clone(), sealed);
            Ok(false)
        }
        EconomyOperationV1::PublishRouteProvider { payload } => {
            require_observation_grant(
                state,
                &command.holder,
                &payload.target_scope,
                &payload.holder,
            )?;
            validate_source_versions(view, &payload.source_versions)?;
            let sealed = payload.clone().seal()?;
            let reference = crate::economy_route_provider_reference(&sealed.id);
            if view
                .domain_record(&reference.clone().into_untyped())?
                .is_some()
            {
                return Err(CanwuError::new(
                    ErrorCode::DuplicateDomainRecord,
                    "economy route provider record already exists",
                ));
            }
            directives.push(BoundaryDirective::MutateRecord {
                mutation: DomainRecordMutation::Create {
                    record: DomainRecordDraft::from_typed(reference, &sealed)?,
                },
                summary: format!("publish economy route provider {}", sealed.id),
            });
            Ok(false)
        }
        EconomyOperationV1::RecordPriceObservation { observation } => {
            require_observation_grant(
                state,
                &command.holder,
                &observation.scope,
                &observation.holder,
            )?;
            let mut sealed = observation.clone();
            sealed.semantic_digest.clear();
            sealed.semantic_digest = canonical_hash("canwu.economy.price-observation.v1", &sealed)?;
            validate_price_observation(&sealed, state)?;
            validate_source_versions(view, &sealed.source_versions)?;
            validate_price_provider_payload(view, &sealed)?;
            state.index_price_observation(&sealed)?;
            state
                .price_heads_by_holder_scope
                .entry(crate::holder_scope_index_key(
                    &sealed.holder,
                    &sealed.scope,
                )?)
                .or_default()
                .insert(
                    crate::price_head_index_key(sealed.kind, &sealed.interpretation_rule_revision),
                    sealed.id.clone(),
                );
            state.price_observations.insert(sealed.id.clone(), sealed);
            Ok(false)
        }
        EconomyOperationV1::PublishPriceProvider { payload } => {
            require_observation_grant(state, &command.holder, &payload.scope, &payload.holder)?;
            validate_source_versions(view, &payload.source_versions)?;
            let sealed = payload.clone().seal()?;
            let reference = crate::economy_price_provider_reference(&sealed.id);
            if view
                .domain_record(&reference.clone().into_untyped())?
                .is_some()
            {
                return Err(CanwuError::new(
                    ErrorCode::DuplicateDomainRecord,
                    "economy price provider record already exists",
                ));
            }
            directives.push(BoundaryDirective::MutateRecord {
                mutation: DomainRecordMutation::Create {
                    record: DomainRecordDraft::from_typed(reference, &sealed)?,
                },
                summary: format!("publish economy price provider {}", sealed.id),
            });
            Ok(false)
        }
        EconomyOperationV1::RecordDeliveryAttempt { attempt } => {
            let economy = state
                .local_economies
                .get(&attempt.economy)
                .ok_or_else(|| missing("delivery local economy is unavailable"))?;
            require_manager(economy, &command.holder)?;
            validate_source_versions(view, &attempt.source_versions)?;
            validate_resource_transfer(view, attempt)?;
            let mut sealed = attempt.clone();
            sealed.semantic_digest.clear();
            sealed.semantic_digest = canonical_hash("canwu.economy.delivery-attempt.v1", &sealed)?;
            validate_delivery_attempt(&sealed)?;
            state.delivery_attempts.insert(sealed.id.clone(), sealed);
            Ok(false)
        }
        EconomyOperationV1::CloseMonth { economy, evidence } => {
            close_month(view, state, economy, evidence, &command.holder, now)?;
            Ok(true)
        }
    }
}

fn publish_externality_participant_provider(
    view: &SimulationView<'_>,
    state: &EconomyReferenceStateV1,
    acquisition: &canwu_resource::CompletionLeaseAcquisitionId,
    directives: &mut Vec<BoundaryDirective>,
) -> Result<(), CanwuError> {
    let participant = state
        .completion_participants
        .get(acquisition)
        .cloned()
        .ok_or_else(|| missing("economy completion participant is unavailable"))?;
    let payload = ForceExternalityCompletionParticipantProviderV1 {
        provider_plugin: PLUGIN_NAME.to_owned(),
        participant,
        semantic_digest: String::new(),
    }
    .seal()?;
    let reference = force_externality_completion_participant_reference(acquisition);
    let mutation = match view.domain_record(&reference.clone().into_untyped())? {
        Some(record) => {
            if record.owner != PLUGIN_NAME {
                return Err(CanwuError::new(
                    ErrorCode::InvalidAuthority,
                    "externality participant provider record is owned by another plugin",
                ));
            }
            DomainRecordMutation::Update {
                record: DomainRecordDraft::from_typed(reference, &payload)?,
                expected_version: record.version,
            }
        }
        None => DomainRecordMutation::Create {
            record: DomainRecordDraft::from_typed(reference, &payload)?,
        },
    };
    directives.push(BoundaryDirective::MutateRecord {
        mutation,
        summary: format!("publish externality completion participant {acquisition}"),
    });
    Ok(())
}

fn validate_economy_decision_command(
    view: &SimulationView<'_>,
    command: &EconomyCommandV1,
    selection: &EconomyDecisionSelectionV1,
) -> Result<(), CanwuError> {
    let ticket = view
        .decision_ticket(selection.ticket)?
        .ok_or_else(|| invalid("economy decision ticket is unavailable"))?;
    let DecisionTicketState::Resolved { option_id, .. } = &ticket.state else {
        return Err(invalid("economy decision ticket is not resolved"));
    };
    let option = ticket
        .option(&selection.option_id)
        .ok_or_else(|| invalid("economy decision option is unavailable"))?;
    let DecisionAction::Command { command: action } = &option.action else {
        return Err(invalid("economy decision option has no command"));
    };
    let expected = serde_json::to_value(
        economy_command(command)
            .map_err(|error| CanwuError::new(ErrorCode::InvalidPayload, error.to_string()))?,
    )
    .map_err(|error| CanwuError::new(ErrorCode::InvalidPayload, error.to_string()))?;
    if option_id != &selection.option_id || action != &expected {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy command is not the exact resolved decision action",
        ));
    }
    Ok(())
}

const fn grain_decision_option_id(decision: crate::GrainDecision) -> &'static str {
    match decision {
        crate::GrainDecision::ReliefFirst => "relief_first",
        crate::GrainDecision::ForceFirst => "force_first",
        crate::GrainDecision::Balanced => "balanced",
        crate::GrainDecision::RequisitionForForce => "requisition_for_force",
    }
}

#[allow(clippy::too_many_lines)]
fn close_month(
    view: &SimulationView<'_>,
    state: &mut EconomyReferenceStateV1,
    economy_id: &crate::LocalEconomyId,
    evidence: &MonthlyEconomyEvidenceV1,
    holder: &canwu_api::KnowledgeHolderRef,
    now: canwu_api::SimTime,
) -> Result<(), CanwuError> {
    validate_source_versions(view, &evidence.source_versions)?;
    // The three demands and the harvest credit, attached when they are
    // hot terminal records.
    let (_, resource_state) = canwu_resource::resource_root_in_view(
        view,
        [
            &evidence.civilian_demand,
            &evidence.relief_demand,
            &evidence.force_demand,
        ]
        .into_iter()
        .map(|demand| canwu_resource::ResourceTerminalRecordKeyV1::Demand(demand.clone()))
        .chain(evidence.harvest_credit.iter().map(|exact| {
            canwu_resource::ResourceTerminalRecordKeyV1::Outcome(exact.operation_key.clone())
        })),
    )?
    .ok_or_else(|| missing("resource runtime is unavailable"))?;
    let civilian = resource_state
        .demands
        .get(&evidence.civilian_demand)
        .ok_or_else(|| missing("civilian demand is unavailable"))?;
    let relief = resource_state
        .demands
        .get(&evidence.relief_demand)
        .ok_or_else(|| missing("relief demand is unavailable"))?;
    let force = resource_state
        .demands
        .get(&evidence.force_demand)
        .ok_or_else(|| missing("force demand is unavailable"))?;
    let mut harvest_credit_sequence = None;
    if let Some(exact) = &evidence.harvest_credit {
        let actual = resource_state
            .outcomes
            .get(&exact.operation_key)
            .ok_or_else(|| missing("harvest credit outcome is unavailable"))?;
        let actual_exact: canwu_resource::ResourceOperationOutcomeVersionV1 = actual.into();
        if &actual_exact != exact || exact.status != ResourceOperationStatus::Applied {
            return Err(CanwuError::new(
                ErrorCode::EvidenceUnavailable,
                "harvest credit outcome does not match authoritative resource state",
            ));
        }
        harvest_credit_sequence = Some(actual.sequence);
    }
    if let Some(force_operation) = &evidence.force_operation {
        let force_record = view
            .typed_domain_record(&force_supply_runtime_reference())?
            .ok_or_else(|| missing("force-supply runtime is unavailable"))?;
        let force_state = force_record.decode_payload::<ForceSupplyRuntimeRecord>()?;
        // The outcome may already be in the force-supply package archive.
        let outcome = canwu_force_supply_reference::force_operation_outcome(
            &force_state,
            view,
            force_operation,
        )?
        .ok_or_else(|| missing("force-supply operation outcome is unavailable"))?;
        if !outcome.applied {
            return Err(CanwuError::new(
                ErrorCode::EvidenceUnavailable,
                "force-supply evidence names a rejected operation",
            ));
        }
    }

    let economy = state
        .local_economies
        .get_mut(economy_id)
        .ok_or_else(|| missing("local economy is unavailable"))?;
    require_manager(economy, holder)?;
    let profile = state
        .profiles
        .get(&economy.profile)
        .ok_or_else(|| missing("local economy profile is unavailable"))?;
    if civilian.requested != profile.consumption.monthly_need
        || relief.requested != profile.relief.monthly_target
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidDomainRecord,
            "monthly demand evidence differs from the compiled economy profile",
        ));
    }
    let month = economy
        .month
        .checked_add(1)
        .ok_or_else(|| invalid("local economy month overflowed"))?;
    let civilian_shortage = civilian.requested.saturating_sub(civilian.fulfilled);
    let wellbeing_cost = civilian_shortage.saturating_mul(u64::from(
        profile.consumption.shortage_wellbeing_cost_per_unit,
    ));
    let relief_gain = relief.fulfilled.saturating_mul(u64::from(
        profile.consumption.relief_wellbeing_gain_per_unit,
    ));
    economy.population_wellbeing_per_mille = economy
        .population_wellbeing_per_mille
        .saturating_sub(u16::try_from(wellbeing_cost).unwrap_or(u16::MAX))
        .saturating_add(u16::try_from(relief_gain).unwrap_or(u16::MAX))
        .min(1_000);
    // Requisition costs are applied only by the exact force-externality ACK path.
    // Monthly closing observes the resulting economy state and must not apply a
    // second copy of the same compiled consequence.
    if economy.latest_decision != crate::GrainDecision::RequisitionForForce {
        economy.cooperation_per_mille = economy.cooperation_per_mille.saturating_add(3).min(1_000);
    }
    let harvest_output = evidence
        .harvest_credit
        .as_ref()
        .map_or(0, |outcome| outcome.quantity);
    if let Some(sequence) = harvest_credit_sequence {
        // Only the profile's harvest month may cite a credit, and only one
        // newer than any credit already cited, so an old credit can neither
        // count twice nor clear a penalty that no harvest used.
        if (month - 1) % 12 + 1 != profile.harvest.harvest_month
            || economy
                .last_harvest_credit_sequence
                .is_some_and(|last| sequence <= last)
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceUnavailable,
                "harvest credit is not a new credit closed in the harvest month",
            ));
        }
        economy.last_harvest_credit_sequence = Some(sequence);
        // A requisition's harvest penalty applies to the next harvest only.
        economy.pending_harvest_penalty_per_mille = 0;
    }
    economy.month = month;
    economy.revision = economy
        .revision
        .checked_add(1)
        .ok_or_else(|| invalid("local economy revision overflowed"))?;

    let mut frame = MonthlyEconomyFrameV1 {
        economy: economy_id.clone(),
        month,
        at: now,
        decision: economy.latest_decision,
        civilian_requested: civilian.requested,
        civilian_fulfilled: civilian.fulfilled,
        civilian_remainder: civilian.remainder(),
        relief_requested: relief.requested,
        relief_fulfilled: relief.fulfilled,
        relief_remainder: relief.remainder(),
        force_requested: force.requested,
        force_fulfilled: force.fulfilled,
        force_remainder: force.remainder(),
        harvest_output,
        population_wellbeing_per_mille: economy.population_wellbeing_per_mille,
        cooperation_per_mille: economy.cooperation_per_mille,
        evidence: evidence.clone(),
        semantic_digest: String::new(),
    };
    frame.semantic_digest = canonical_hash("canwu.economy.monthly-frame.v1", &frame)?;
    let frames = state.frames.entry(economy_id.clone()).or_default();
    if frames.len() >= state.limits.max_frames_per_economy {
        return Err(CanwuError::new(
            ErrorCode::QueryBudgetExceeded,
            "economy frame hot cap requires archive progress",
        ));
    }
    frames.push(frame);
    let mut head = EconomyObservationHeadV1 {
        economy: economy_id.clone(),
        scope: economy.scope.clone(),
        observed_at: now,
        population_wellbeing_per_mille: economy.population_wellbeing_per_mille,
        cooperation_per_mille: economy.cooperation_per_mille,
        relief_open: relief.requested > 0,
        rationed: civilian.remainder() > 0 || relief.remainder() > 0,
        requisitioned: economy.latest_decision == crate::GrainDecision::RequisitionForForce,
        reserve_release_allowed: economy.latest_decision != crate::GrainDecision::ForceFirst,
        source_versions: evidence.source_versions.clone(),
        semantic_digest: String::new(),
    };
    head.semantic_digest = canonical_hash("canwu.economy.observation-head.v1", &head)?;
    state.push_observation_head(holder, head)
}

fn validate_resource_transfer(
    view: &SimulationView<'_>,
    attempt: &EconomyDeliveryAttemptV1,
) -> Result<(), CanwuError> {
    let (_, state) = canwu_resource::resource_root_in_view(
        view,
        [canwu_resource::ResourceTerminalRecordKeyV1::Transfer(
            attempt.resource_transfer.clone(),
        )],
    )?
    .ok_or_else(|| missing("resource runtime is unavailable"))?;
    let transfer = state
        .transfers
        .get(&attempt.resource_transfer)
        .ok_or_else(|| missing("resource transfer is unavailable"))?;
    let disposition_matches = match attempt.disposition {
        DeliveryDispositionV1::Pending => matches!(
            transfer.state,
            ResourceTransferState::PendingDispatch
                | ResourceTransferState::InTransit
                | ResourceTransferState::ArrivalPending
                | ResourceTransferState::ReturnPending
        ),
        DeliveryDispositionV1::Accepted => transfer.state == ResourceTransferState::Accepted,
        DeliveryDispositionV1::Lost => transfer.state == ResourceTransferState::Lost,
        DeliveryDispositionV1::Returned => transfer.state == ResourceTransferState::Returned,
        DeliveryDispositionV1::CancelledBeforeDebit => {
            transfer.state == ResourceTransferState::Cancelled && transfer.escrow == 0
        }
        DeliveryDispositionV1::ExternalOutflow => {
            transfer.state == ResourceTransferState::ExternalOutflowSettled
        }
    };
    if !disposition_matches
        || transfer
            .transport
            .as_ref()
            .is_some_and(|transport| transport.execution != attempt.execution.id)
    {
        return Err(CanwuError::new(
            ErrorCode::EvidenceUnavailable,
            "delivery attempt differs from the authoritative resource transfer",
        ));
    }
    Ok(())
}

fn validate_source_versions(
    view: &SimulationView<'_>,
    versions: &[canwu_api::DomainRecordVersionRef],
) -> Result<(), CanwuError> {
    if versions.len() > crate::MAX_OBSERVATION_FACTS {
        return Err(CanwuError::new(
            ErrorCode::QueryBudgetExceeded,
            "economy evidence exceeds its bounded source-version budget",
        ));
    }
    for version in versions {
        if !cites_known_version(view, version)? {
            return Err(CanwuError::new(
                ErrorCode::EvidenceUnavailable,
                "economy evidence source version is unavailable",
            ));
        }
    }
    Ok(())
}

/// Whether a citation is consistent with a live record's current-version
/// index: the current version must match it exactly, and an older version must
/// precede it in both number and establishment. Sources order the initial
/// scenario first, then boundary changes by boundary and change index. An
/// older citation's establishment source is not proven. Evidence cannot decide
/// even this much: sealing drops every receipt no live record depends on,
/// while exact replay retains them all.
pub(crate) fn cites_known_version(
    view: &SimulationView<'_>,
    version: &canwu_api::DomainRecordVersionRef,
) -> Result<bool, CanwuError> {
    Ok(view
        .current_domain_record_version(&version.record)?
        .is_some_and(|current| {
            if version.version == current.version {
                *version == current
            } else {
                (1..current.version).contains(&version.version)
                    && version.established_by < current.established_by
            }
        }))
}

/// Reads the resource package archive through this view. Resource archiving
/// moves terminal records out of live state, and the host gives a live run and
/// its replay the same authenticated archive store, so a record read here is
/// persisted state, not retained evidence.
struct ViewResourceArchive<'a>(&'a SimulationView<'a>);

impl canwu_resource::ResourceArchiveStore for ViewResourceArchive<'_> {
    fn store_resource_archive_object(
        &self,
        _namespace: &str,
        _object_id: &str,
        _bytes: &[u8],
    ) -> Result<(), canwu_resource::ResourceError> {
        Err(canwu_resource::ResourceError::InvalidLifecycle(
            "economy resource archive view is read-only".to_owned(),
        ))
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_resource::ResourceError> {
        self.0
            .plugin_archive_object(namespace, object_id)
            .map_err(|error| canwu_resource::ResourceError::InvalidDefinition(error.to_string()))
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &canwu_resource::ResourceArchiveRetentionHandleV1,
    ) -> Result<(), canwu_resource::ResourceError> {
        Err(canwu_resource::ResourceError::InvalidLifecycle(
            "economy resource archive view cannot persist retention".to_owned(),
        ))
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: canwu_resource::ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), canwu_resource::ResourceError> {
        Err(canwu_resource::ResourceError::InvalidLifecycle(
            "economy resource archive view cannot finalize retention".to_owned(),
        ))
    }
}

/// One resource terminal record from live state, or from the resource package
/// archive once archiving has moved it out. The archive lookup is bounded and
/// fails only when the archive cannot be read, which is a boundary error,
/// never a durable rejection.
///
/// Under the resource archive horizon (G-140) only a record in the window is
/// returned: one behind the cut (`BehindHorizon`) reads as missing, as an
/// `Absent` one does, so the caller meets its recorded "missing" refusal.
/// Every record a live object of economy or force-supply reads is pinned by
/// its holder and carried, so a held record is never behind the cut.
fn resource_terminal_record<T: Clone>(
    view: &SimulationView<'_>,
    state: &canwu_resource::ResourceState,
    live: Option<&T>,
    key: &canwu_resource::ResourceTerminalRecordKeyV1,
    archived: fn(canwu_resource::ResourceTerminalArchivePayloadV1) -> Option<T>,
) -> Result<Option<T>, CanwuError> {
    if let Some(value) = live {
        return Ok(Some(value.clone()));
    }
    canwu_resource::archived_resource_terminal_record(state, &ViewResourceArchive(view), key)
        .map(|record| record.found().and_then(|record| archived(record.payload)))
        .map_err(|error| {
            CanwuError::new(
                ErrorCode::InvalidArchive,
                format!("resource archive lookup failed: {error}"),
            )
        })
}

/// Whether the resource outcome of `operation_key` is archived where an
/// economy pin may not reach it (G-140, §4): behind the archive line, or
/// behind the cut. A key with no outcome anywhere, or one the resource root
/// holds, is free to pin. Only an unreadable archive fails, as a boundary
/// error.
fn resource_outcome_archived_behind_line(
    view: &SimulationView<'_>,
    operation_key: &canwu_resource::ResourceOperationKey,
) -> Result<bool, CanwuError> {
    let key = canwu_resource::ResourceTerminalRecordKeyV1::Outcome(operation_key.clone());
    if canwu_resource::resource_archive_pin_admissible_in_view(view, &key)? {
        return Ok(false);
    }
    let Some((_, resource)) = canwu_resource::resource_root_in_view(view, [key.clone()])? else {
        return Ok(false);
    };
    let answer = canwu_resource::archived_resource_terminal_record(
        &resource,
        &ViewResourceArchive(view),
        &key,
    )
    .map_err(|error| {
        CanwuError::new(
            ErrorCode::InvalidArchive,
            format!("resource archive lookup failed: {error}"),
        )
    })?;
    Ok(!matches!(answer, canwu_api::ArchivedRecordV1::Absent))
}

fn resource_outcome(
    view: &SimulationView<'_>,
    state: &canwu_resource::ResourceState,
    operation_key: &canwu_resource::ResourceOperationKey,
) -> Result<Option<canwu_resource::ResourceOperationOutcome>, CanwuError> {
    resource_terminal_record(
        view,
        state,
        state.outcomes.get(operation_key),
        &canwu_resource::ResourceTerminalRecordKeyV1::Outcome(operation_key.clone()),
        |payload| match payload {
            canwu_resource::ResourceTerminalArchivePayloadV1::Outcome(outcome) => Some(outcome),
            _ => None,
        },
    )
}

fn require_observation_grant(
    state: &EconomyReferenceStateV1,
    command_holder: &canwu_api::KnowledgeHolderRef,
    scope: &canwu_resource::ResourceScopeId,
    observation_holder: &canwu_api::KnowledgeHolderRef,
) -> Result<(), CanwuError> {
    let manager_authorized = state
        .local_economies
        .values()
        .any(|economy| &economy.scope == scope && &economy.manager == command_holder);
    if !manager_authorized
        || state
            .observation_grant_by_holder_scope
            .get(&crate::holder_scope_index_key(observation_holder, scope)?)
            .and_then(|grant| state.observation_grants.get(grant))
            .is_none_or(|grant| {
                &grant.holder != observation_holder || !grant.scopes.contains(scope)
            })
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy observation requires a scope manager and an independently granted holder",
        ));
    }
    Ok(())
}

/// Provider records are created once and never updated, so a cited provider
/// version must be the live record's current version, whose body is live
/// state. An older body is readable only while its evidence is retained.
fn current_provider_record<T: canwu_api::DomainRecordType>(
    view: &SimulationView<'_>,
    source: &canwu_api::DomainRecordVersionRef,
    non_authoritative: &'static str,
) -> Result<DomainRecord, CanwuError> {
    if !source.record.kind.matches_type::<T>() {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            non_authoritative,
        ));
    }
    if view.current_domain_record_version(&source.record)?.as_ref() != Some(source) {
        return Err(CanwuError::new(
            ErrorCode::DomainRecordVersionConflict,
            "economy provider source is not the provider's current version",
        ));
    }
    let record = view
        .domain_record(&source.record)?
        .cloned()
        .ok_or_else(|| missing("economy provider body is unavailable"))?;
    if record.owner != PLUGIN_NAME {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            non_authoritative,
        ));
    }
    Ok(record)
}

fn validate_route_provider_payload(
    view: &SimulationView<'_>,
    observation: &EconomyRouteObservationV1,
) -> Result<(), CanwuError> {
    let record = current_provider_record::<crate::EconomyRouteProviderRecord>(
        view,
        &observation.provider_source,
        "economy route observation cites a non-authoritative provider",
    )?;
    let payload = record.decode_payload::<crate::EconomyRouteProviderRecord>()?;
    let mut detached = payload.clone();
    let recorded = std::mem::take(&mut detached.semantic_digest);
    if recorded != canonical_hash("canwu.economy.route-provider-payload.v1", &detached)?
        || payload.holder != observation.holder
        || payload.route_key != observation.route_key
        || payload.target_scope != observation.target_scope
        || payload.source_scope != observation.source_scope
        || payload.observed_at != observation.observed_at
        || payload.reachable != observation.reachable
        || payload.delay_minutes != observation.delay_minutes
        || payload.confidence_per_mille != observation.confidence_per_mille
        || payload.source_versions != observation.source_versions
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy route provider payload does not authorize every observation field",
        ));
    }
    Ok(())
}

/// A participant transition may cite only the force runtime's current version,
/// whose body is live state. An older body is readable only while the host
/// retains its evidence, and exact replay always retains it, so accepting one
/// would let a sealed run and its replay settle the same command differently.
fn validate_completion_coordinator_source(
    view: &SimulationView<'_>,
    source: &canwu_api::DomainRecordVersionRef,
) -> Result<canwu_force_supply_reference::ForceSupplyStateV1, CanwuError> {
    let non_force = || {
        CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy completion participant cites a non-force coordinator",
        )
    };
    if source.record != force_supply_runtime_reference().into_untyped() {
        return Err(non_force());
    }
    if view.current_domain_record_version(&source.record)?.as_ref() != Some(source) {
        return Err(CanwuError::new(
            ErrorCode::DomainRecordVersionConflict,
            "force completion coordinator source is not the current coordinator version",
        ));
    }
    let record = view
        .typed_domain_record(&force_supply_runtime_reference())?
        .ok_or_else(|| missing("force completion coordinator is unavailable"))?;
    if record.owner != canwu_force_supply_reference::PLUGIN_NAME {
        return Err(non_force());
    }
    record.decode_payload::<ForceSupplyRuntimeRecord>()
}

fn validate_completion_coordinator(
    view: &SimulationView<'_>,
    request: &canwu_resource::RequestExternalCompletionParticipantGrantV1,
) -> Result<(), CanwuError> {
    let state = validate_completion_coordinator_source(view, &request.coordinator_source)?;
    let acquisition = state
        .completion_leases
        .acquisitions
        .get(&request.acquisition)
        .ok_or_else(|| missing("force completion acquisition is unavailable"))?;
    if acquisition.revision != request.coordinator_acquisition_revision
        || acquisition.operation_key != request.operation_key
        || acquisition.holder != request.holder
        || acquisition.operation_namespace != request.operation_namespace
        || acquisition.eligibility_time != request.eligibility_time
        || acquisition.eligibility_envelope.digest != request.eligibility_envelope_digest
        || acquisition.recipe != request.recipe
        || acquisition.policy_class != request.policy_class
        || !acquisition.expected_participants.contains(PLUGIN_NAME)
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy completion participant request differs from its exact force acquisition",
        ));
    }
    Ok(())
}

fn validate_completion_coordinator_transition(
    view: &SimulationView<'_>,
    source: &canwu_api::DomainRecordVersionRef,
    participant: &canwu_resource::ExternalCompletionParticipantGrantV1,
    certificate: Option<&canwu_resource::CompletionLeaseActivationCertificateV1>,
) -> Result<(), CanwuError> {
    let state = validate_completion_coordinator_source(view, source)?;
    let acquisition = state
        .completion_leases
        .acquisitions
        .get(&participant.grant.acquisition)
        .ok_or_else(|| missing("force completion acquisition is unavailable"))?;
    let authoritative = state
        .completion_participant_grants
        .get(&participant.grant.acquisition)
        .and_then(|participants| participants.get(PLUGIN_NAME))
        .ok_or_else(|| missing("force coordinator has no exact economy participant"))?;
    if authoritative != participant
        || acquisition.operation_key != participant.grant.operation_key
        || acquisition.holder != participant.holder
        || acquisition.operation_namespace != participant.operation_namespace
        || acquisition.eligibility_time != participant.eligibility_time
        || acquisition.eligibility_envelope.digest != participant.eligibility_envelope_digest
        || acquisition.recipe != participant.recipe
        || acquisition.policy_class != participant.policy_class
        || certificate.is_some_and(|certificate| {
            state.completion_leases.certificate(&acquisition.id) != Some(certificate)
                || certificate.prepared_grants.iter().all(|(grant, revision)| {
                    grant != &participant.grant.id || revision != &participant.grant.revision
                })
        })
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy completion transition differs from the exact force coordinator body",
        ));
    }
    Ok(())
}

fn validate_price_provider_payload(
    view: &SimulationView<'_>,
    observation: &EconomyPriceObservationV1,
) -> Result<(), CanwuError> {
    let record = current_provider_record::<crate::EconomyPriceProviderRecord>(
        view,
        &observation.provider_source,
        "economy price observation cites a non-authoritative provider",
    )?;
    let payload = record.decode_payload::<crate::EconomyPriceProviderRecord>()?;
    let mut detached = payload.clone();
    let recorded = std::mem::take(&mut detached.semantic_digest);
    if recorded != canonical_hash("canwu.economy.price-provider-payload.v1", &detached)?
        || payload.holder != observation.holder
        || payload.scope != observation.scope
        || payload.observed_at != observation.observed_at
        || payload.kind != observation.kind
        || payload.resource_revision != observation.resource_revision
        || payload.quality != observation.quality
        || payload.unit_revision != observation.unit_revision
        || payload.observed_scaled != observation.observed_scaled
        || payload.baseline_scaled != observation.baseline_scaled
        || payload.scale != observation.scale
        || payload.effective_from != observation.effective_from
        || payload.effective_until != observation.effective_until
        || payload.interpretation_rule_revision != observation.interpretation_rule_revision
        || payload.confidence_per_mille != observation.confidence_per_mille
        || payload.source_versions != observation.source_versions
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy price provider payload does not authorize every observation field",
        ));
    }
    Ok(())
}

fn require_manager(
    economy: &LocalEconomyV1,
    holder: &canwu_api::KnowledgeHolderRef,
) -> Result<(), CanwuError> {
    if &economy.manager == holder {
        Ok(())
    } else {
        Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "holder does not manage this local economy",
        ))
    }
}

#[allow(clippy::too_many_lines)]
fn apply_force_externalities(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let Some(economy_record) = view
        .typed_domain_record(&economy_reference_runtime_reference())?
        .cloned()
    else {
        return Ok(BoundaryProposal::default());
    };
    let Some(force_record) = view
        .typed_domain_record(&force_supply_runtime_reference())?
        .cloned()
    else {
        return Ok(BoundaryProposal::default());
    };
    let mut economy_state = economy_record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
    let force_state = force_record.decode_payload::<ForceSupplyRuntimeRecord>()?;
    economy_state.validate()?;
    force_state.validate()?;
    let mut intents: Vec<_> = force_state.externality_intents.values().cloned().collect();
    intents.sort_by(|left, right| left.id.cmp(&right.id));
    // Each local economy's revision at the visible runtime version.
    let visible_revisions: BTreeMap<_, _> = economy_state
        .local_economies
        .iter()
        .map(|(id, economy)| (id.clone(), economy.revision))
        .collect();
    let mut directives = Vec::new();
    let mut economy_changed = false;
    for intent in intents {
        let saga = force_state
            .sagas
            .get(&intent.saga)
            .ok_or_else(|| invalid("force externality saga is unavailable"))?;
        if saga.externality_intent.as_ref() != Some(&intent.id) {
            return Err(invalid(
                "force externality is not the exact intent retained by its saga",
            ));
        }
        if saga.externality_outcome_source.is_some() {
            continue;
        }
        let outcome_id = ExternalityOutcomeId::new(format!(
            "canwu.economy-reference:externality-outcome:{}",
            intent.id.as_str()
        ))?;
        let reference = force_externality_outcome_reference(&outcome_id);
        if view.typed_domain_record(&reference)?.is_some() {
            continue;
        }
        // The outcome takes a hot slot of the economy root. While none is
        // free the intent waits in the force-supply root, and a later
        // boundary of this system materializes it once an archive commit
        // has made room; nothing fails.
        if economy_state.externality_outcomes.len() >= economy_state.limits.max_operation_outcomes {
            continue;
        }
        // The same wait when the outcome would take the root past the share
        // of its byte cap operations may fill: what this intent changes is
        // undone, and a later boundary materializes it.
        let before_intent = economy_state.clone();
        let directives_before_intent = directives.len();
        let force_intent = force_state
            .intents
            .get(&saga.intent)
            .ok_or_else(|| invalid("force externality source intent is unavailable"))?;
        let acquisition = &force_intent.completion_certificate.acquisition;
        // A target is exact while its local economy keeps the revision it had
        // at the economy runtime version the requisition locked. A lock on the
        // visible version compares with the revisions before any externality
        // in this boundary, so two intents holding that lock cannot both change
        // one local economy. A lock on an earlier version compares with the
        // revisions saved when this plugin's participant grant took the lock;
        // the participant's own grant and prepare advance the runtime record
        // but no local economy. This target check reads persisted state only,
        // never a retained historical body; the scope check below reads the
        // live resource runtime for the same reason.
        let locked_revisions = if intent.expected_economy_target.record
            != economy_reference_runtime_reference().into_untyped()
        {
            None
        } else if intent.expected_economy_target.version == economy_record.version {
            Some(visible_revisions.clone())
        } else {
            let expected_target = canwu_resource::CompletionLockedTargetV1::ExternalRecord {
                version: intent.expected_economy_target.clone(),
            };
            economy_state
                .completion_participants
                .get(acquisition)
                .filter(|participant| participant.grant.target_versions == [expected_target])
                .and_then(|_| economy_state.completion_target_revisions.get(acquisition))
                .cloned()
        };
        if economy_state
            .completion_participants
            .contains_key(acquisition)
        {
            let coordinator_source = view
                .current_domain_record_version(&force_record.reference)?
                .ok_or_else(|| invalid("force coordinator exact version is unavailable"))?;
            economy_state.consume_completion_participant(
                canwu_resource::ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source,
                    certificate: force_intent.completion_certificate.clone(),
                    at: force_intent.completion_certificate.eligibility_time,
                },
            )?;
            economy_state.complete_completion_participant(
                &canwu_resource::CompleteExternalCompletionParticipantGrantV1 {
                    acquisition: acquisition.clone(),
                    operation_key: force_intent.resource_operation_key.clone(),
                },
            )?;
            // The force coordinator acknowledges the externality against this
            // provider record, so it must carry the completed grant.
            publish_externality_participant_provider(
                view,
                &economy_state,
                acquisition,
                &mut directives,
            )?;
        }
        let authoritative_scope =
            authoritative_force_externality_scope(view, &force_state, &intent)?;
        let policy = force_state
            .requisition_policies
            .get(&intent.policy)
            .ok_or_else(|| invalid("force externality intent policy is unavailable"))?;
        let candidate_ids: Vec<_> = economy_state
            .local_economies
            .values()
            .filter(|economy| {
                locked_revisions
                    .as_ref()
                    .and_then(|locked| locked.get(&economy.id))
                    == Some(&economy.revision)
            })
            .filter(|economy| {
                economy_state
                    .profiles
                    .get(&economy.profile)
                    .is_some_and(|profile| profile.compiled_content_hash == policy.content_hash)
            })
            .filter(|economy| economy.scope == authoritative_scope)
            .map(|economy| economy.id.clone())
            .collect();
        let (disposition, resulting_target_revision, blocker) = match policy.applicability {
            ExternalityApplicability::ExternalityNotApplicable => {
                (ExternalityOutcomeDisposition::NotApplicable, None, None)
            }
            ExternalityApplicability::ExplicitUnknown => (
                ExternalityOutcomeDisposition::Rejected,
                None,
                Some("compiled externality applicability is explicitly unknown".to_owned()),
            ),
            ExternalityApplicability::Required if candidate_ids.len() == 1 => {
                let economy = economy_state
                    .local_economies
                    .get_mut(&candidate_ids[0])
                    .ok_or_else(|| invalid("matched economy target disappeared"))?;
                economy.cooperation_per_mille = apply_per_mille_delta(
                    economy.cooperation_per_mille,
                    intent.cooperation_delta_per_mille,
                );
                economy.pending_harvest_penalty_per_mille = apply_cost_delta(
                    economy.pending_harvest_penalty_per_mille,
                    intent.harvest_input_delta_per_mille,
                );
                economy.revision = economy
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("economy externality target revision overflowed"))?;
                (
                    ExternalityOutcomeDisposition::Applied,
                    Some(economy.revision),
                    None,
                )
            }
            ExternalityApplicability::Required => (
                ExternalityOutcomeDisposition::Rejected,
                None,
                Some(
                    if candidate_ids.is_empty() {
                        "no exact economy target matched the expected revision, content, and authoritative resource scope"
                    } else {
                        "more than one economy target matched the expected revision, content, and authoritative resource scope"
                    }
                    .to_owned(),
                ),
            ),
        };
        let mut outcome = EconomyExternalityOutcomeVersionV1 {
            id: outcome_id,
            revision: 1,
            intent: intent.id.clone(),
            disposition,
            expected_target: intent.expected_economy_target.clone(),
            resulting_target_revision,
            blocker,
            semantic_digest: String::new(),
        };
        outcome.semantic_digest = canonical_hash(
            "canwu.force-supply.economy-externality-outcome.v1",
            &outcome,
        )?;
        economy_state
            .externality_outcomes
            .insert(outcome.id.clone(), outcome.clone());
        if economy_state.encoded_len()?
            > canwu_force_supply_reference::package_operation_state_bytes(
                economy_state.limits.max_state_bytes,
            )
        {
            economy_state = before_intent;
            directives.truncate(directives_before_intent);
            continue;
        }
        economy_changed = true;
        directives.push(BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Create {
                record: DomainRecordDraft::from_typed(reference, &outcome)?,
            },
            summary: format!(
                "materialize exact requisition externality outcome {}",
                outcome.id
            ),
        });
    }
    if economy_changed {
        economy_state.revision = economy_state
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("economy runtime revision overflowed on externality"))?;
        economy_state.validate()?;
        directives.push(BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Update {
                record: economy_state.draft()?,
                expected_version: economy_record.version,
            },
            summary: "apply compiled force requisition externalities".to_owned(),
        });
    }
    if directives.is_empty() {
        return Ok(BoundaryProposal::default());
    }
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

fn archive_externality_retirements(
    view: &SimulationView<'_>,
    state: &EconomyReferenceStateV1,
    commit: &crate::VerifiedEconomyArchiveCommitV1,
) -> Result<Vec<BoundaryDirective>, CanwuError> {
    let force = view
        .typed_domain_record(&force_supply_runtime_reference())?
        .map(canwu_api::DomainRecord::decode_payload::<ForceSupplyRuntimeRecord>)
        .transpose()?;
    let mut directives = Vec::new();
    for key in &commit.selected {
        let crate::EconomyArchiveKeyV1::ExternalityOutcome(id) = key else {
            continue;
        };
        let outcome = state
            .externality_outcomes
            .get(id)
            .ok_or_else(|| invalid("economy archive externality outcome disappeared"))?;
        if force.as_ref().is_some_and(|force| {
            force
                .sagas
                .values()
                .any(|saga| saga.externality_outcome.as_ref().map(|value| &value.id) == Some(id))
                || force.terminal_receipts.values().any(|receipt| {
                    receipt.externality_outcome.as_ref().map(|value| &value.id) == Some(id)
                })
        }) {
            return Err(CanwuError::new(
                ErrorCode::InvalidArchive,
                "economy externality outcome still has a hot force continuation",
            ));
        }
        let reference = force_externality_outcome_reference(id).into_untyped();
        let record = view
            .domain_record(&reference)?
            .ok_or_else(|| invalid("economy externality provider record disappeared"))?;
        if record.version != outcome.revision
            || record.decode_payload::<ForceExternalityOutcomeProviderRecord>()? != *outcome
        {
            return Err(invalid(
                "economy externality provider record differs from archive payload",
            ));
        }
        directives.push(BoundaryDirective::MutateRecord {
            mutation: DomainRecordMutation::Retire {
                record: reference,
                expected_version: record.version,
                successor: None,
            },
            summary: format!("retire archived economy externality outcome {id}"),
        });
    }
    Ok(directives)
}

#[allow(clippy::too_many_lines)]
fn authoritative_force_externality_scope(
    view: &SimulationView<'_>,
    force_state: &canwu_force_supply_reference::ForceSupplyStateV1,
    externality: &canwu_force_supply_reference::ForceExternalityIntent,
) -> Result<canwu_resource::ResourceScopeId, CanwuError> {
    let saga = force_state
        .sagas
        .get(&externality.saga)
        .ok_or_else(|| invalid("force externality saga is unavailable"))?;
    if saga.externality_intent.as_ref() != Some(&externality.id) {
        return Err(invalid(
            "force externality is not the exact intent retained by its saga",
        ));
    }
    let consumption_intent = force_state
        .intents
        .get(&saga.intent)
        .ok_or_else(|| invalid("force externality source consumption intent is unavailable"))?;
    if consumption_intent.resource_operation_key != externality.operation_key
        || consumption_intent.resource_outcome.as_ref() != Some(&externality.resource_outcome)
    {
        return Err(invalid(
            "force externality differs from its exact resource consumption outcome",
        ));
    }
    let source = consumption_intent
        .resource_outcome_source
        .as_ref()
        .ok_or_else(|| invalid("force externality lacks an exact resource provider version"))?;
    if source.record != resource_runtime_reference().into_untyped() {
        return Err(invalid(
            "force externality does not cite the authoritative resource root",
        ));
    }
    // The cited version's body is readable only while the host retains its
    // evidence, and exact replay always retains it. Read the live resource
    // runtime instead. The outcome, consumed leg, settled consumption, account
    // binding, and definition checked below never change once written, and an
    // account's revision only grows, so live state shows the cited version's
    // facts in a sealed run and its replay alike. Terminal records that
    // resource archiving has moved out are read from its package archive.
    if !cites_known_version(view, source)? {
        return Err(invalid(
            "force externality resource provider version is unknown",
        ));
    }
    let mut reader = canwu_resource::ResourceRootReader::load(view)?
        .ok_or_else(|| invalid("force externality resource runtime is unavailable"))?;
    if reader.live_record().owner != canwu_resource::PLUGIN_NAME {
        return Err(invalid(
            "force externality resource provider is not resource-owned",
        ));
    }
    // The outcome and the consumed leg, then the consumption the outcome
    // names, attached when they are hot terminal records.
    reader.attach([
        canwu_resource::ResourceTerminalRecordKeyV1::Outcome(externality.operation_key.clone()),
        canwu_resource::ResourceTerminalRecordKeyV1::AllocationLeg(
            consumption_intent.allocation.id.clone(),
        ),
    ])?;
    if let Some(canwu_resource::ResourceRecordRefV1::Consumption(consumption)) = reader
        .state()
        .outcomes
        .get(&externality.operation_key)
        .and_then(|outcome| outcome.result_ref.clone())
    {
        reader.attach([canwu_resource::ResourceTerminalRecordKeyV1::Consumption(
            consumption,
        )])?;
    }
    // The leg's account, with its definition, lives in the resource account
    // buckets; it is attached by identity, so the scope reads the same once
    // archiving has moved the leg out.
    reader.attach_live([canwu_resource::ResourceLiveRecordKeyV1::Account(
        consumption_intent.allocation.account.clone(),
    )])?;
    let resource_record = reader.live_record().clone();
    let resource_state = reader.into_state();
    resource_state.validate().map_err(|error| {
        invalid(format!(
            "force externality resource state is invalid: {error}"
        ))
    })?;
    if resource_record.version != resource_state.state_revision.get() {
        return Err(invalid(
            "force externality resource provider record and state revisions differ",
        ));
    }
    let outcome = resource_outcome(view, &resource_state, &externality.operation_key)?
        .ok_or_else(|| invalid("force externality resource outcome is unavailable"))?;
    if canwu_resource::ResourceOperationOutcomeVersionV1::from(&outcome)
        != externality.resource_outcome
    {
        return Err(invalid(
            "force externality resource outcome differs from its provider version",
        ));
    }
    let allocation = resource_terminal_record(
        view,
        &resource_state,
        resource_state
            .allocation_legs
            .get(&consumption_intent.allocation.id),
        &canwu_resource::ResourceTerminalRecordKeyV1::AllocationLeg(
            consumption_intent.allocation.id.clone(),
        ),
        |payload| match payload {
            canwu_resource::ResourceTerminalArchivePayloadV1::AllocationLeg(leg) => Some(leg),
            _ => None,
        },
    )?
    .ok_or_else(|| invalid("force externality allocation is unavailable"))?;
    let exact = &consumption_intent.allocation;
    let consumed_leg_revision = exact
        .revision
        .get()
        .checked_add(1)
        .ok_or_else(|| invalid("force externality allocation revision overflowed"))?;
    if allocation.revision.get() != consumed_leg_revision
        || allocation.account != exact.account
        || allocation.account_revision != exact.account_revision
        || allocation.resource_revision != exact.resource_revision
        || allocation.unit_revision != exact.unit_revision
        || allocation.quantity != exact.quantity
        || allocation.status != canwu_resource::AllocationLegStatus::Consumed
    {
        return Err(invalid(
            "force externality allocation is not the authoritative consumed successor of its exact reservation",
        ));
    }
    let Some(canwu_resource::ResourceRecordRefV1::Consumption(consumption_id)) =
        &outcome.result_ref
    else {
        return Err(invalid(
            "force externality resource outcome does not identify a consumption",
        ));
    };
    let consumption = resource_terminal_record(
        view,
        &resource_state,
        resource_state.consumptions.get(consumption_id),
        &canwu_resource::ResourceTerminalRecordKeyV1::Consumption(consumption_id.clone()),
        |payload| match payload {
            canwu_resource::ResourceTerminalArchivePayloadV1::Consumption(consumption) => {
                Some(consumption)
            }
            _ => None,
        },
    )?
    .ok_or_else(|| invalid("force externality resource consumption is unavailable"))?;
    // The consumer evidence must equal the force version the completion
    // certificate locked, checked below, so its body is never read: every
    // version of the force runtime has its record kind's owner, which the live
    // record shows.
    let force_owner = view
        .typed_domain_record(&force_supply_runtime_reference())?
        .map(|record| record.owner.clone())
        .ok_or_else(|| invalid("force externality force runtime is unavailable"))?;
    let expected_force_evidence = consumption_intent
        .completion_certificate
        .locked_target_versions
        .iter()
        .find_map(|target| match target {
            canwu_resource::CompletionLockedTargetV1::ExternalRecord { version }
                if version.record == force_supply_runtime_reference().into_untyped() =>
            {
                Some(version)
            }
            _ => None,
        })
        .ok_or_else(|| invalid("force intent completion certificate lacks force evidence"))?;
    if consumption.operation_key != externality.operation_key
        || consumption.id != consumption_intent.consumption_id
        || consumption.allocation_leg != allocation.id
        || consumption.account != allocation.account
        || consumption.resource_revision != allocation.resource_revision
        || consumption.unit_revision != allocation.unit_revision
        || consumption.quantity != allocation.quantity
        || consumption.consumer_evidence.record != force_supply_runtime_reference().into_untyped()
        || &consumption.consumer_evidence != expected_force_evidence
        || force_owner != canwu_force_supply_reference::PLUGIN_NAME
        || consumption.status != canwu_resource::ConsumptionStatus::Settled
    {
        return Err(invalid(
            "force externality consumption differs from its exact authoritative binding",
        ));
    }
    let account = resource_state
        .accounts
        .get(&allocation.account)
        .ok_or_else(|| invalid("force externality allocation account is unavailable"))?;
    let consumed_account_revision = exact
        .account_revision
        .get()
        .checked_add(1)
        .ok_or_else(|| invalid("force externality account revision overflowed"))?;
    if account.revision.get() < consumed_account_revision
        || account.resource_revision != allocation.resource_revision
        || account.unit_revision != allocation.unit_revision
    {
        return Err(invalid(
            "force externality allocation account differs from its exact binding",
        ));
    }
    resource_state
        .definitions
        .get(&account.resource_revision)
        .map(|definition| definition.scope.clone())
        .ok_or_else(|| invalid("force externality resource definition is unavailable"))
}

fn acknowledge_force_externalities(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    let Some(force_record) = view
        .typed_domain_record(&force_supply_runtime_reference())?
        .cloned()
    else {
        return Ok(BoundaryProposal::default());
    };
    let force_state = force_record.decode_payload::<ForceSupplyRuntimeRecord>()?;
    let mut sagas: Vec<_> = force_state.sagas.values().collect();
    sagas.sort_by(|left, right| left.id.cmp(&right.id));
    let mut directives = Vec::new();
    for saga in sagas {
        let Some(intent_id) = &saga.externality_intent else {
            continue;
        };
        if saga.externality_outcome_source.is_some() {
            continue;
        }
        let outcome_id = ExternalityOutcomeId::new(format!(
            "canwu.economy-reference:externality-outcome:{}",
            intent_id.as_str()
        ))?;
        let reference = force_externality_outcome_reference(&outcome_id).into_untyped();
        let Some(authoritative_outcome) = view.proposed_domain_record_version(&reference)? else {
            continue;
        };
        let acquisition = &force_state.intents[&saga.intent]
            .completion_certificate
            .acquisition;
        let participant_reference =
            force_externality_completion_participant_reference(acquisition).into_untyped();
        let authoritative_participant = view
            .current_domain_record_version(&participant_reference)?
            .ok_or_else(|| invalid("externality completion participant source is unavailable"))?;
        directives.push(BoundaryDirective::SchedulePluginIngress {
            target_plugin: canwu_force_supply_reference::PLUGIN_NAME.to_owned(),
            after: SimDuration::ZERO,
            packet_type: canwu_force_supply_reference::FORCE_EXTERNALITY_OUTCOME_INGRESS.to_owned(),
            priority: 0,
            payload: encode(&ExternalityOutcomePacketV1 {
                saga: saga.id.clone(),
                authoritative_outcome,
                authoritative_participant,
            })?,
            affected: force_state
                .forces
                .get(&saga.force)
                .map(|force| holder_entity(&force.holder))
                .into_iter()
                .collect(),
        });
    }
    Ok(BoundaryProposal {
        directives,
        ..BoundaryProposal::default()
    })
}

fn apply_per_mille_delta(value: u16, delta: i16) -> u16 {
    if delta >= 0 {
        value.saturating_add(delta.unsigned_abs()).min(1_000)
    } else {
        value.saturating_sub(delta.unsigned_abs())
    }
}

fn apply_cost_delta(value: u16, delta: i16) -> u16 {
    if delta <= 0 {
        value.saturating_add(delta.unsigned_abs()).min(1_000)
    } else {
        value.saturating_sub(delta.unsigned_abs())
    }
}

fn validate_economy_candidate(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    if let Some(record) = view.typed_domain_record(&economy_reference_runtime_reference())? {
        let state = record.decode_payload::<EconomyReferenceRuntimeRecord>()?;
        state.validate()?;
        if record.version != state.revision || state.draft()?.payload != record.payload {
            return Err(invalid(
                "economy-reference candidate record differs from its canonical state",
            ));
        }
    }
    Ok(BoundaryProposal::default())
}

fn economy_state_key() -> StateKey {
    StateKey::new(PLUGIN_NAMESPACE, "runtime")
}

fn externality_outcome_state_key() -> StateKey {
    StateKey::new(
        canwu_force_supply_reference::PLUGIN_NAMESPACE,
        "externality-outcome",
    )
}

fn externality_participant_state_key() -> StateKey {
    StateKey::new(
        canwu_force_supply_reference::PLUGIN_NAMESPACE,
        "externality-completion-participant",
    )
}

fn require_holder_authority(
    context: &CommandContext,
    holder: &canwu_api::KnowledgeHolderRef,
) -> Result<(), CanwuError> {
    let authorized = match holder {
        canwu_api::KnowledgeHolderRef::Person(person) => {
            let origin_matches =
                context.authority.decision_origin == DecisionOrigin::Actor { actor: *person };
            let issuer_matches = match &context.issuer {
                Issuer::Actor(actor) => actor == person,
                Issuer::Human(controller) | Issuer::Ai(controller) => {
                    context.decision_controller_id.as_deref() == Some(controller)
                }
                _ => false,
            };
            origin_matches && issuer_matches
        }
        canwu_api::KnowledgeHolderRef::Entity(entity) => {
            context.authority.command_subject.as_ref() == Some(entity)
                && context.decision_controller_id.is_some()
        }
    };
    if authorized {
        Ok(())
    } else {
        Err(CanwuError::new(
            ErrorCode::InvalidAuthority,
            "economy-reference command issuer is not authorized for its holder",
        ))
    }
}

fn holder_entity(holder: &canwu_api::KnowledgeHolderRef) -> canwu_api::EntityRef {
    match holder {
        canwu_api::KnowledgeHolderRef::Person(person) => canwu_api::EntityRef::Person(*person),
        canwu_api::KnowledgeHolderRef::Entity(entity) => entity.clone(),
    }
}

fn expected_domain_rejection(error: &CanwuError) -> bool {
    matches!(
        error.code,
        ErrorCode::InvalidAuthority
            | ErrorCode::InvalidDomainRecord
            | ErrorCode::DomainRecordNotFound
            | ErrorCode::DomainRecordVersionConflict
            | ErrorCode::DuplicateDomainRecord
            | ErrorCode::IdempotencyConflict
            | ErrorCode::InvalidPayload
            | ErrorCode::ValueOutOfRange
            | ErrorCode::EvidenceUnavailable
            | ErrorCode::QueryBudgetExceeded
    )
}

/// Stores, verifies, and queues an economy archive commit. Takes either
/// runtime handle, [`canwu_api::Canwu`] or [`canwu_api::CompactedCanwu`].
///
/// The batch must equal what the current root and `store` prepare. The
/// commit is refused here, and nothing is queued, when it could take the
/// economy root past its maintenance-receipt or retention-handle bound once
/// it and the commits already queued settle (see
/// [`canwu_force_supply_reference::package_archive_commit_room`]); the
/// boundary that settled such a commit would fail and could not be stepped
/// past. The batch is prepared again with the run's force-supply root, so a
/// batch that selects an externality outcome the force-supply root still
/// holds hot is refused too.
pub fn enqueue_economy_archive<H: canwu_api::CanwuRun + ?Sized>(
    canwu: &mut H,
    prepared: &crate::PreparedEconomyArchiveBatchV1,
    store: &dyn canwu_force_supply_reference::PackageArchiveStore,
) -> Result<EconomyArchiveIngressReceiptV1, CanwuError> {
    let state = canwu_api::typed_domain_record(canwu, &economy_reference_runtime_reference())
        .ok_or_else(|| invalid("economy runtime is unavailable"))?
        .decode_payload::<EconomyReferenceRuntimeRecord>()?;
    let force = canwu_api::typed_domain_record(canwu, &force_supply_runtime_reference())
        .map(canwu_api::DomainRecord::decode_payload::<ForceSupplyRuntimeRecord>)
        .transpose()?;
    if state.prepare_economy_archive(prepared.selected.len(), store, force.as_ref())? != *prepared {
        return Err(invalid(
            "economy archive batch is stale or non-canonical: prepare it from the current economy and force-supply roots",
        ));
    }
    canwu_force_supply_reference::package_archive_commit_room(
        canwu,
        PLUGIN_NAME,
        ECONOMY_ARCHIVE_COMMIT_INGRESS,
        state.archive_maintenance_receipts.len(),
        state.archive_retention_handles.len(),
    )?;
    let commit = prepared.store_and_verify(crate::ECONOMY_ARCHIVE_DOMAIN, store)?;
    let permit = ECONOMY_ARCHIVE_PERMIT
        .get()
        .ok_or_else(|| invalid("economy archive ingress is not registered"))?;
    let mut durable = commit.retention.clone();
    durable.phase = canwu_force_supply_reference::PackageArchiveRetentionPhaseV1::DurableIngress;
    durable.semantic_digest.clear();
    durable.semantic_digest =
        canonical_hash("canwu.economy-reference.archive-retention.v1", &durable)?;
    store.persist_package_archive_retention(&durable)?;
    let ingress = canwu.enqueue_permitted_plugin_ingress(
        PluginIngressRequest::new(
            PLUGIN_NAME,
            ECONOMY_ARCHIVE_COMMIT_INGRESS,
            canwu.time(),
            serde_json::to_value(&commit).map_err(|error| invalid(error.to_string()))?,
        )
        .with_archive_retention([PluginArchiveRetention {
            namespace: crate::ECONOMY_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
            object_id: commit.directory_root.clone(),
        }]),
        permit,
    )?;
    Ok(EconomyArchiveIngressReceiptV1 {
        ingress,
        retention_handle_id: commit.retention.id,
        directory_root: commit.directory_root,
    })
}

/// Finalizes an economy archive retention handle and queues its
/// acknowledgement. Takes either runtime handle, [`canwu_api::Canwu`] or [`canwu_api::CompactedCanwu`].
///
/// The handle is finalized as committed when the commit applied, and as
/// rejected stale otherwise. The acknowledgement removes the handle from the
/// root and folds the receipts recorded under it into the root's receipt
/// chain. A call after that acknowledgement settled does nothing and returns
/// `None`, so a host may retry a finalization it is unsure of; a call before
/// the commit settled is refused (see
/// [`canwu_force_supply_reference::package_archive_finalization`]).
pub fn finalize_economy_archive_retention<H: canwu_api::CanwuRun + ?Sized>(
    canwu: &mut H,
    store: &dyn canwu_force_supply_reference::PackageArchiveStore,
    ingress: &EconomyArchiveIngressReceiptV1,
) -> Result<Option<canwu_api::IngressReceipt>, CanwuError> {
    let state = canwu_api::typed_domain_record(canwu, &economy_reference_runtime_reference())
        .ok_or_else(|| invalid("economy runtime is unavailable"))?
        .decode_payload::<EconomyReferenceRuntimeRecord>()?;
    let Some((receipt, phase)) = canwu_force_supply_reference::package_archive_finalization(
        &state.archive_retention_handles,
        &state.archive_maintenance_receipts,
        store,
        &ingress.retention_handle_id,
        &ingress.directory_root,
    )?
    else {
        return Ok(None);
    };
    let stored = store
        .load_package_archive_retention(&ingress.retention_handle_id)?
        .ok_or_else(|| invalid("economy archive retention handle is unavailable"))?;
    let finalized = canwu_force_supply_reference::sealed_archive_retention(
        crate::ECONOMY_ARCHIVE_DOMAIN,
        canwu_force_supply_reference::PackageArchiveRetentionHandleV1 { phase, ..stored },
    )?;
    store.finalize_package_archive_retention(&finalized)?;
    let permit = ECONOMY_ARCHIVE_ACK_PERMIT
        .get()
        .ok_or_else(|| invalid("economy archive acknowledgement is not registered"))?;
    canwu
        .enqueue_permitted_plugin_ingress(
            PluginIngressRequest::new(
                PLUGIN_NAME,
                ECONOMY_ARCHIVE_RETENTION_ACK_INGRESS,
                canwu.time(),
                serde_json::to_value(EconomyArchiveRetentionAcknowledgementV1 { receipt })
                    .map_err(|error| invalid(error.to_string()))?,
            ),
            permit,
        )
        .map(Some)
}

fn error_code(code: &ErrorCode) -> &'static str {
    match code {
        ErrorCode::InvalidAuthority => "invalid_authority",
        ErrorCode::InvalidDomainRecord => "invalid_domain_record",
        ErrorCode::DomainRecordNotFound => "domain_record_not_found",
        ErrorCode::DomainRecordVersionConflict => "domain_record_version_conflict",
        ErrorCode::DuplicateDomainRecord => "duplicate_domain_record",
        ErrorCode::IdempotencyConflict => "idempotency_conflict",
        ErrorCode::InvalidPayload => "invalid_payload",
        ErrorCode::ValueOutOfRange => "value_out_of_range",
        ErrorCode::EvidenceUnavailable => "evidence_unavailable",
        ErrorCode::QueryBudgetExceeded => "query_budget_exceeded",
        _ => "economy_operation_rejected",
    }
}

fn missing(message: impl Into<String>) -> CanwuError {
    CanwuError::new(ErrorCode::DomainRecordNotFound, message)
}

fn invalid(message: impl Into<String>) -> CanwuError {
    CanwuError::new(ErrorCode::InvalidDomainRecord, message)
}

fn decode<T: serde::de::DeserializeOwned>(value: &Value, label: &str) -> Result<T, CanwuError> {
    serde_json::from_value(value.clone()).map_err(|error| {
        CanwuError::new(
            ErrorCode::InvalidPayload,
            format!("{label} could not be decoded: {error}"),
        )
    })
}

fn encode<T: Serialize>(value: &T) -> Result<Value, CanwuError> {
    serde_json::to_value(value).map_err(|error| {
        CanwuError::new(
            ErrorCode::InvalidPayload,
            format!("economy-reference payload could not be encoded: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use canwu_api::{KnowledgeHolderRef, PersonId};
    use std::collections::BTreeSet;

    #[test]
    fn scope_manager_can_publish_for_an_independently_granted_observer() {
        let manager = KnowledgeHolderRef::Person(PersonId::new(1));
        let observer = KnowledgeHolderRef::Person(PersonId::new(2));
        let scope = canwu_resource::ResourceScopeId::new(
            "canwu.economy-reference:scope:independent-observer",
        )
        .expect("scope");
        let mut state = EconomyReferenceStateV1::default();
        state.local_economies.insert(
            crate::LocalEconomyId::new("canwu.economy-reference:economy:observer-test")
                .expect("economy"),
            LocalEconomyV1 {
                id: crate::LocalEconomyId::new("canwu.economy-reference:economy:observer-test")
                    .expect("economy"),
                revision: 1,
                manager: manager.clone(),
                scope: scope.clone(),
                profile: crate::EconomyProfileId::new(
                    "canwu.economy-reference:profile:observer-test",
                )
                .expect("profile"),
                month: 0,
                population_wellbeing_per_mille: 1_000,
                cooperation_per_mille: 1_000,
                pending_harvest_penalty_per_mille: 0,
                latest_decision: crate::GrainDecision::Balanced,
                last_harvest_credit_sequence: None,
            },
        );
        let grant = crate::EconomyObservationGrantV1 {
            id: crate::EconomyObservationGrantId::new(
                "canwu.economy-reference:observation-grant:observer-test",
            )
            .expect("grant"),
            holder: observer.clone(),
            scopes: BTreeSet::from([scope.clone()]),
            delay_minutes: 0,
            confidence_per_mille: 900,
        };
        state.observation_grant_by_holder_scope.insert(
            crate::holder_scope_index_key(&observer, &scope).expect("key"),
            grant.id.clone(),
        );
        state.observation_grants.insert(grant.id.clone(), grant);

        require_observation_grant(&state, &manager, &scope, &observer)
            .expect("manager-authenticated publication");
        assert!(require_observation_grant(&state, &observer, &scope, &observer).is_err());
    }
}
